use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt, io,
    ops::Range,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use crate::{
    btrfs::{
        BlockId, Child, ChunkMap, Fault, FileEntry, FolderLocation, Node, RootEntry,
        SUPERBLOCK_ADDRESS, SUPERBLOCK_SIZE, Superblock, TreeRoot,
    },
    disk::{AlignedBuffer, Disk},
    protocol::{BOOT, Message, Place, ROOT_FOLDER, Record, Subvolume, TOP_LEVEL},
};

const READERS: usize = 4;
const JOINED_GAP: u64 = 256 << 10;
const LARGEST_READ: u64 = 4 << 20;
const ATTEMPTS_PER_BLOCK: usize = 4;
const TOP_BLOCKS: usize = 320;
const BLOCKS_PER_TOP_FOLDER: usize = 4;
const FOLDERS_PER_TOP_FOLDER: usize = 48;
const MOST_PASSES: usize = 60;

#[derive(Debug)]
pub enum Error {
    Unsupported(String),
    Damaged,
    TooBusy,
    Disk(io::Error),
    Output(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Unsupported(reason) => write!(f, "{reason}"),
            Error::Damaged => write!(f, "the file system's metadata is damaged"),
            Error::TooBusy => write!(f, "the disk kept changing during the scan"),
            Error::Disk(error) => write!(f, "the disk couldn't be read: {error}"),
            Error::Output(error) => write!(f, "the result couldn't be sent: {error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<Fault> for Interruption {
    fn from(fault: Fault) -> Self {
        match fault {
            Fault::Stale => Interruption::Restart,
            Fault::Unsupported(reason) => Interruption::Stop(Error::Unsupported(reason)),
            Fault::Malformed => Interruption::Stop(Error::Damaged),
        }
    }
}

enum Interruption {
    Restart,
    Stop(Error),
}

pub struct BootFiles {
    pub place: Place,
    pub records: Vec<u8>,
}

pub fn scan(
    disk: &dyn Disk,
    boot: Option<BootFiles>,
    send: impl Fn(Message) -> io::Result<()> + Sync,
) -> Result<(), Error> {
    let mut scanner = Scanner {
        disk,
        branches: HashMap::new(),
        failures: Mutex::default(),
        sent: HashMap::new(),
        next_id: 0,
    };
    let boot = match boot {
        Some(BootFiles { place, records }) => {
            let id = scanner.new_id();
            send(Message::Leaf { id, records }).map_err(Error::Output)?;
            Some(Subvolume {
                id: BOOT,
                place: Some(place),
                leaves: vec![id],
            })
        }
        None => None,
    };
    for _ in 0..MOST_PASSES {
        match scanner.pass(&boot, &send) {
            Ok(()) => return send(Message::Done).map_err(Error::Output),
            Err(Interruption::Restart) => {}
            Err(Interruption::Stop(error)) => return Err(error),
        }
        if scanner
            .failures
            .lock()
            .unwrap()
            .values()
            .any(|&count| count >= ATTEMPTS_PER_BLOCK)
        {
            return Err(Error::Damaged);
        }
    }
    Err(Error::TooBusy)
}

struct Scanner<'a> {
    disk: &'a dyn Disk,
    branches: HashMap<BlockId, Vec<Child>>,
    failures: Mutex<HashMap<BlockId, usize>>,
    sent: HashMap<BlockId, u32>,
    next_id: u32,
}

struct Layout {
    superblock: Superblock,
    chunks: ChunkMap,
}

struct TreeWalk {
    id: u64,
    level: u8,
    blocks: Vec<Child>,
}

impl TreeWalk {
    fn new(id: u64, root: TreeRoot) -> Self {
        Self {
            id,
            level: root.level,
            blocks: vec![Child {
                first_object: 0,
                block: root.block,
            }],
        }
    }

    fn blocks_of(&self, inode: u64) -> impl Iterator<Item = BlockId> {
        let after = self
            .blocks
            .partition_point(|child| child.first_object < inode);
        self.blocks[after.saturating_sub(1)..]
            .iter()
            .take_while(move |child| child.first_object <= inode)
            .map(|child| child.block)
    }
}

impl Scanner<'_> {
    fn pass(
        &mut self,
        boot: &Option<Subvolume>,
        send: &(impl Fn(Message) -> io::Result<()> + Sync),
    ) -> Result<(), Interruption> {
        let layout = self.layout()?;
        let (trees, mut places) = self.subvolumes(&layout)?;
        let trees = self.descend(&layout, trees)?;

        let mut unread = Vec::new();
        let mut ids = HashMap::new();
        let mut plan: Vec<_> = boot.iter().cloned().collect();
        for tree in &trees {
            let mut leaves = Vec::with_capacity(tree.blocks.len());
            for &Child { block, .. } in &tree.blocks {
                let id = match ids.get(&block).or_else(|| self.sent.get(&block)) {
                    Some(&id) => id,
                    None => {
                        unread.push(block);
                        self.new_id()
                    }
                };
                ids.insert(block, id);
                leaves.push(id);
            }
            plan.push(Subvolume {
                id: tree.id,
                place: places.remove(&tree.id),
                leaves,
            });
        }
        let output = |error| Interruption::Stop(Error::Output(error));
        send(Message::Plan(plan)).map_err(output)?;

        let arrived = Mutex::new(HashMap::new());
        let deliver = |block: BlockId, node: &Node| {
            let mut records = Vec::new();
            node.file_entries(|entry| record(entry).encode(&mut records))?;
            let id = ids[&block];
            send(Message::Leaf { id, records }).map_err(output)?;
            arrived.lock().unwrap().insert(block, id);
            Ok(())
        };
        let mut result = Ok(());
        if self.sent.is_empty() {
            result = self.read_top_folders(&layout, &trees, deliver);
            unread.retain(|block| !arrived.lock().unwrap().contains_key(block));
        }
        if !matches!(result, Err(Interruption::Stop(_))) {
            result = self.read(&layout, 0, &unread, deliver).and(result);
        }
        self.sent.extend(arrived.into_inner().unwrap());
        result
    }

    fn read_top_folders(
        &self,
        layout: &Layout,
        trees: &[TreeWalk],
        deliver: impl Fn(BlockId, &Node) -> Result<(), Interruption> + Sync,
    ) -> Result<(), Interruption> {
        let trees: HashMap<_, _> = trees.iter().map(|tree| (tree.id, tree)).collect();
        let mut done = HashSet::new();
        let mut folders = vec![(TOP_LEVEL, ROOT_FOLDER)];
        while !folders.is_empty() && done.len() < TOP_BLOCKS {
            let mut blocks = Vec::new();
            let mut owners: HashMap<BlockId, Vec<(u64, u64)>> = HashMap::new();
            for &(id, inode) in &folders {
                let Some(tree) = trees.get(&id) else {
                    continue;
                };
                for block in tree.blocks_of(inode).take(BLOCKS_PER_TOP_FOLDER) {
                    if done.contains(&block) || done.len() == TOP_BLOCKS {
                        continue;
                    }
                    let owners = owners.entry(block).or_default();
                    if owners.is_empty() {
                        blocks.push(block);
                    }
                    owners.push((id, inode));
                }
            }
            blocks.truncate(TOP_BLOCKS - done.len());
            done.extend(blocks.iter().copied());
            let inside = Mutex::new(BTreeMap::<_, Vec<_>>::new());
            self.read(layout, 0, &blocks, |block, node| {
                node.folders_inside(|parent, location| {
                    for &(id, inode) in &owners[&block] {
                        if inode != parent {
                            continue;
                        }
                        let folder = match location {
                            FolderLocation::Inode(inode) => (id, inode),
                            FolderLocation::Subvolume(id) => (id, ROOT_FOLDER),
                        };
                        let mut inside = inside.lock().unwrap();
                        let siblings = inside.entry((id, inode)).or_default();
                        if siblings.len() < FOLDERS_PER_TOP_FOLDER {
                            siblings.push(folder);
                        }
                    }
                })?;
                deliver(block, node)
            })?;
            folders = inside
                .into_inner()
                .unwrap()
                .into_values()
                .flatten()
                .collect();
        }
        Ok(())
    }

    fn new_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id - 1
    }

    fn layout(&self) -> Result<Layout, Interruption> {
        let mut buffer = AlignedBuffer::default();
        let block = buffer.sized(SUPERBLOCK_SIZE);
        self.disk
            .read_at(block, SUPERBLOCK_ADDRESS)
            .map_err(|error| Interruption::Stop(Error::Disk(error)))?;
        let block: &[u8; SUPERBLOCK_SIZE] = (&*block).try_into().expect("the size is fixed");
        let superblock = Superblock::parse(block)?;
        let mut layout = Layout {
            chunks: superblock.system_chunks.clone(),
            superblock,
        };
        let chunk_tree = TreeWalk::new(0, layout.superblock.chunk_tree);
        let chunks = Mutex::new(layout.chunks.clone());
        self.leaves(&layout, chunk_tree, |node| {
            node.add_chunks(&mut chunks.lock().unwrap())
        })?;
        layout.chunks = chunks.into_inner().unwrap();
        Ok(layout)
    }

    fn subvolumes(
        &self,
        layout: &Layout,
    ) -> Result<(Vec<TreeWalk>, HashMap<u64, Place>), Interruption> {
        let found = Mutex::new((Vec::new(), HashMap::new()));
        let root_tree = TreeWalk::new(0, layout.superblock.root_tree);
        self.leaves(layout, root_tree, |node| {
            let (trees, places) = &mut *found.lock().unwrap();
            node.root_entries(|entry| {
                match entry {
                    RootEntry::Subvolume(subvolume) => {
                        trees.push(TreeWalk::new(subvolume.id, subvolume.root));
                    }
                    RootEntry::Reference(reference) => {
                        places.insert(
                            reference.child,
                            Place {
                                subvolume: reference.parent,
                                folder: reference.folder,
                                name: reference.name.to_vec(),
                            },
                        );
                    }
                }
                Ok(())
            })
        })?;
        let (mut trees, places) = found.into_inner().unwrap();
        trees.sort_by_key(|tree| tree.id);
        Ok((trees, places))
    }

    fn leaves(
        &self,
        layout: &Layout,
        tree: TreeWalk,
        visit: impl Fn(&Node) -> Result<(), Fault> + Sync,
    ) -> Result<(), Interruption> {
        let mut blocks: Vec<_> = tree.blocks.iter().map(|child| child.block).collect();
        for level in (1..=tree.level).rev() {
            let children = Mutex::new(Vec::new());
            self.read(layout, level, &blocks, |_, node| {
                children.lock().unwrap().extend(node.children()?);
                Ok(())
            })?;
            blocks = children
                .into_inner()
                .unwrap()
                .into_iter()
                .map(|child: Child| child.block)
                .collect();
        }
        self.read(layout, 0, &blocks, |_, node| Ok(visit(node)?))
    }

    fn descend(
        &mut self,
        layout: &Layout,
        mut trees: Vec<TreeWalk>,
    ) -> Result<Vec<TreeWalk>, Interruption> {
        let highest = trees.iter().map(|tree| tree.level).max().unwrap_or(0);
        let mut current = HashSet::new();
        for level in (1..=highest).rev() {
            let wanted: HashSet<_> = trees
                .iter()
                .filter(|tree| tree.level == level)
                .flat_map(|tree| tree.blocks.iter().map(|child| child.block))
                .collect();
            let unread: Vec<_> = wanted
                .iter()
                .filter(|block| !self.branches.contains_key(block))
                .copied()
                .collect();
            let found = Mutex::new(Vec::new());
            let result = self.read(layout, level, &unread, |block, node| {
                let children = node.children()?;
                found.lock().unwrap().push((block, children));
                Ok(())
            });
            self.branches.extend(found.into_inner().unwrap());
            result?;
            for tree in trees.iter_mut().filter(|tree| tree.level == level) {
                tree.blocks = tree
                    .blocks
                    .iter()
                    .flat_map(|child| self.branches[&child.block].iter().copied())
                    .collect();
                tree.level -= 1;
            }
            current.extend(wanted);
        }
        self.branches.retain(|block, _| current.contains(block));
        Ok(trees)
    }

    fn read(
        &self,
        layout: &Layout,
        level: u8,
        blocks: &[BlockId],
        visit: impl Fn(BlockId, &Node) -> Result<(), Interruption> + Sync,
    ) -> Result<(), Interruption> {
        let node_size = layout.superblock.node_size;
        let mut located = blocks
            .iter()
            .map(|&block| {
                let copy = *self.failures.lock().unwrap().get(&block).unwrap_or(&0);
                Ok((layout.chunks.locate(block.address, node_size, copy)?, block))
            })
            .collect::<Result<Vec<_>, Fault>>()?;
        located.sort_unstable_by_key(|&(position, block)| (position, block.address));
        let runs = join_neighbours(&located, node_size as u64);

        let next = AtomicUsize::new(0);
        let interruption = Mutex::new(None);
        let work = || {
            let mut buffer = AlignedBuffer::default();
            while let Some(run) = runs.get(next.fetch_add(1, Ordering::Relaxed)) {
                for (block, outcome) in
                    self.read_run(layout, level, &located[run.clone()], &mut buffer, &visit)
                {
                    let mut interruption = interruption.lock().unwrap();
                    match outcome {
                        Interruption::Restart => {
                            *self.failures.lock().unwrap().entry(block).or_insert(0) += 1;
                            interruption.get_or_insert(Interruption::Restart);
                        }
                        stop => {
                            *interruption = Some(stop);
                            next.store(runs.len(), Ordering::Relaxed);
                            return;
                        }
                    }
                }
            }
        };
        thread::scope(|scope| {
            for _ in 1..READERS.min(runs.len()) {
                scope.spawn(work);
            }
            work();
        });
        match interruption.into_inner().unwrap() {
            Some(interruption) => Err(interruption),
            None => Ok(()),
        }
    }

    fn read_run(
        &self,
        layout: &Layout,
        level: u8,
        run: &[(u64, BlockId)],
        buffer: &mut AlignedBuffer,
        visit: &(impl Fn(BlockId, &Node) -> Result<(), Interruption> + Sync),
    ) -> Vec<(BlockId, Interruption)> {
        let node_size = layout.superblock.node_size;
        let start = run[0].0;
        let length = (run[run.len() - 1].0 - start) as usize + node_size;
        let bytes = buffer.sized(length);
        if self.disk.read_at(bytes, start).is_err() {
            if let [(_, block)] = run {
                return vec![(*block, Interruption::Restart)];
            }
            return run
                .chunks(1)
                .flat_map(|single| self.read_run(layout, level, single, buffer, visit))
                .collect();
        }
        run.iter()
            .filter_map(|&(position, block)| {
                let offset = (position - start) as usize;
                let content = &bytes[offset..offset + node_size];
                layout
                    .superblock
                    .open_node(content, block, level)
                    .map_err(Interruption::from)
                    .and_then(|node| visit(block, &node))
                    .err()
                    .map(|interruption| (block, interruption))
            })
            .collect()
    }
}

fn record(entry: FileEntry) -> Record {
    match entry {
        FileEntry::Name {
            inode,
            parent,
            name,
        } => Record::Name {
            inode,
            parent,
            name,
        },
        FileEntry::Extent {
            inode,
            address,
            bytes,
        } => Record::Extent {
            inode,
            address,
            bytes,
        },
        FileEntry::Length { inode, bytes } => Record::Length { inode, bytes },
    }
}

fn join_neighbours(located: &[(u64, BlockId)], node_size: u64) -> Vec<Range<usize>> {
    let mut runs: Vec<Range<usize>> = Vec::new();
    for (index, &(position, _)) in located.iter().enumerate() {
        if let Some(run) = runs.last_mut() {
            let start = located[run.start].0;
            let previous_end = located[run.end - 1].0 + node_size;
            if position.saturating_sub(previous_end) <= JOINED_GAP
                && position + node_size - start <= LARGEST_READ
            {
                run.end = index + 1;
                continue;
            }
        }
        runs.push(index..index + 1);
    }
    runs
}
