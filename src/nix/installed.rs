use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use jiff::Timestamp;
use rusqlite::{Connection, OpenFlags};

use super::{STORE, pages::table_pages, readahead::read_ahead_in_disk_order};

const DATABASE: &str = "/nix/var/nix/db/db.sqlite";
pub const PROFILES: &str = "/nix/var/nix/profiles";
const RUNNING: &str = "/run/current-system";
const BOOTED: &str = "/run/booted-system";

pub struct Installed {
    pub packages: Packages,
    pub generations: Vec<InstalledGeneration>,
    pub current: Option<u32>,
    pub running: Option<String>,
    pub booted: Option<String>,
    pub roots: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct InstalledGeneration {
    pub number: u32,
    pub created: Timestamp,
    pub system: String,
}

#[derive(Default)]
pub struct Packages {
    pub names: Vec<String>,
    pub keeps: Vec<Vec<u32>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Rules {
    outputs_keep_recipes: bool,
    recipes_keep_outputs: bool,
}

impl Installed {
    pub fn read() -> Result<Self, String> {
        let rules = rules(&output_of(
            Command::new("nix")
                .args(["--extra-experimental-features", "nix-command"])
                .args(["config", "show"])
                .env("NIX_USER_CONF_FILES", ""),
        )?);
        let roots = roots(&output_of(
            Command::new("nix-store").args(["--gc", "--print-roots"]),
        )?);
        let packages = packages(Path::new(DATABASE), rules)
            .map_err(|error| format!("Nix's package list couldn't be read: {error}."))?;
        let (generations, current) = generations(Path::new(PROFILES))
            .map_err(|error| format!("The system generations couldn't be read: {error}."))?;
        Ok(Self {
            packages,
            generations,
            current,
            running: linked_package(Path::new(RUNNING)),
            booted: linked_package(Path::new(BOOTED)),
            roots,
        })
    }
}

fn output_of(command: &mut Command) -> Result<String, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{program} couldn't start: {error}."))?;
    if !output.status.success() {
        let problem = reason_in(&output.stderr);
        return Err(format!("{program} failed: {problem}."));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn reason_in(errors: &[u8]) -> String {
    let errors = String::from_utf8_lossy(errors);
    let reason = errors.trim().lines().last().unwrap_or("no reason given");
    reason.trim_end_matches('.').to_owned()
}

fn rules(settings: &str) -> Rules {
    let is_on = |name| {
        settings
            .lines()
            .filter_map(|line| line.split_once(" = "))
            .any(|setting| setting == (name, "true"))
    };
    Rules {
        outputs_keep_recipes: is_on("keep-derivations"),
        recipes_keep_outputs: is_on("keep-outputs"),
    }
}

fn package_in(path: &str) -> Option<&str> {
    let inside = path.strip_prefix(STORE)?.strip_prefix('/')?;
    inside.split('/').next().filter(|name| !name.is_empty())
}

fn linked_package(link: &Path) -> Option<String> {
    let target = fs::read_link(link).ok()?;
    package_in(target.to_str()?).map(str::to_owned)
}

fn generation_number(link_name: &str) -> Option<u32> {
    let number = link_name.strip_prefix("system-")?.strip_suffix("-link")?;
    number.parse().ok()
}

fn is_counted_separately(link: &str) -> bool {
    let is_generation = link
        .strip_prefix(PROFILES)
        .and_then(|name| name.strip_prefix('/'))
        .is_some_and(|name| generation_number(name).is_some());
    is_generation || [RUNNING, BOOTED].contains(&link)
}

fn roots(listing: &str) -> Vec<String> {
    listing
        .lines()
        .filter_map(|line| line.rsplit_once(" -> "))
        .filter(|(link, _)| !is_counted_separately(link.trim_matches('"')))
        .filter_map(|(_, target)| package_in(target.trim_matches('"')))
        .map(str::to_owned)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect()
}

fn generations(profiles: &Path) -> io::Result<(Vec<InstalledGeneration>, Option<u32>)> {
    let mut generations = Vec::new();
    for entry in fs::read_dir(profiles)? {
        let entry = entry?;
        let Some(number) = entry.file_name().to_str().and_then(generation_number) else {
            continue;
        };
        let Some(system) = linked_package(&entry.path()) else {
            continue;
        };
        let created = entry.metadata()?.modified()?;
        generations.push(InstalledGeneration {
            number,
            created: Timestamp::try_from(created).map_err(io::Error::other)?,
            system,
        });
    }
    let current = fs::read_link(profiles.join("system")).ok();
    let current = current.and_then(|link| generation_number(link.file_name()?.to_str()?));
    Ok((generations, current))
}

fn packages(database: &Path, rules: Rules) -> rusqlite::Result<Packages> {
    let shared = OpenFlags::SQLITE_OPEN_READ_ONLY;
    let read = Connection::open_with_flags(database, shared)
        .and_then(|connection| read_packages(&connection, database, rules));
    match read {
        Err(_) if has_no_pending_writes(database) => {
            let uri = format!("file:{}?immutable=1", database.display());
            let flags = shared | OpenFlags::SQLITE_OPEN_URI;
            read_packages(&Connection::open_with_flags(uri, flags)?, database, rules)
        }
        read => read,
    }
}

fn has_no_pending_writes(database: &Path) -> bool {
    let mut log = PathBuf::from(database).into_os_string();
    log.push("-wal");
    match fs::metadata(log) {
        Ok(log) => log.len() == 0,
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

fn load_tables(connection: &Connection, database: &Path) -> rusqlite::Result<()> {
    let page_size: u32 = connection.query_row("PRAGMA page_size", [], |row| row.get(0))?;
    let mut tables = connection.prepare(
        "SELECT rootpage FROM sqlite_schema
        WHERE type = 'table' AND name IN ('ValidPaths', 'Refs', 'DerivationOutputs')",
    )?;
    let first_pages = tables
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<u32>>>()?;
    let _ = File::open(database).and_then(|file| {
        let mut pages = Vec::new();
        for first_page in first_pages {
            pages.extend(table_pages(&file, page_size.into(), first_page)?);
        }
        read_ahead_in_disk_order(&file, &pages)
    });
    Ok(())
}

fn read_packages(
    connection: &Connection,
    database: &Path,
    rules: Rules,
) -> rusqlite::Result<Packages> {
    let snapshot = connection.unchecked_transaction()?;
    load_tables(&snapshot, database)?;
    let mut names = Vec::new();
    let mut recipes = Vec::new();
    let mut positions = HashMap::new();
    let mut paths = snapshot.prepare("SELECT id, path, deriver FROM ValidPaths NOT INDEXED")?;
    let mut rows = paths.query([])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(1)?;
        let recipe: Option<String> = row.get(2)?;
        if let Some(name) = package_in(&path) {
            positions.insert(row.get::<_, i64>(0)?, names.len() as u32);
            names.push(name.to_owned());
            recipes.push(recipe.as_deref().and_then(package_in).map(str::to_owned));
        }
    }

    let mut keeps = vec![Vec::new(); names.len()];
    let mut references = snapshot.prepare("SELECT referrer, reference FROM Refs NOT INDEXED")?;
    let mut rows = references.query([])?;
    while let Some(row) = rows.next()? {
        let ends = (positions.get(&row.get(0)?), positions.get(&row.get(1)?));
        if let (Some(&from), Some(&to)) = ends {
            keeps[from as usize].push(to);
        }
    }

    let by_name: HashMap<_, _> = names.iter().map(String::as_str).zip(0u32..).collect();
    let mut outputs = snapshot.prepare("SELECT drv, path FROM DerivationOutputs NOT INDEXED")?;
    let mut rows = outputs.query([])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(1)?;
        let output = package_in(&path).and_then(|name| by_name.get(name));
        let (Some(&recipe), Some(&output)) = (positions.get(&row.get(0)?), output) else {
            continue;
        };
        let made_by = recipes[output as usize].as_ref();
        if rules.outputs_keep_recipes && made_by == Some(&names[recipe as usize]) {
            keeps[output as usize].push(recipe);
        }
        if rules.recipes_keep_outputs {
            keeps[recipe as usize].push(output);
        }
    }
    Ok(Packages { names, keeps })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    const RECORDS: &str = "
        CREATE TABLE ValidPaths (id integer primary key, path text, deriver text);
        CREATE TABLE Refs (referrer integer, reference integer);
        CREATE TABLE DerivationOutputs (drv integer, id text, path text);
        INSERT INTO ValidPaths VALUES
            (1, '/nix/store/a-app', '/nix/store/r-app.drv'),
            (4, '/nix/store/b-library', NULL),
            (9, '/nix/store/r-app.drv', NULL),
            (12, '/nix/store/a-app-docs', '/nix/store/gone.drv');
        INSERT INTO Refs VALUES (1, 4), (1, 1);
        INSERT INTO DerivationOutputs VALUES
            (9, 'out', '/nix/store/a-app'), (9, 'doc', '/nix/store/a-app-docs');";

    fn kept(packages: &Packages) -> Vec<(&str, Vec<&str>)> {
        let name = |&package: &u32| packages.names[package as usize].as_str();
        packages
            .names
            .iter()
            .zip(&packages.keeps)
            .map(|(package, keeps)| (package.as_str(), keeps.iter().map(name).collect()))
            .collect()
    }

    #[test]
    fn packages_keep_what_nix_settings_say_they_keep() {
        let folder = tempfile::tempdir().unwrap();
        let database = folder.path().join("db.sqlite");
        let writer = Connection::open(&database).unwrap();
        writer
            .query_row("PRAGMA journal_mode = wal", [], |_| Ok(()))
            .unwrap();
        writer.execute_batch(RECORDS).unwrap();
        let read = |rules| packages(&database, rules).unwrap();
        let by_default = Rules {
            outputs_keep_recipes: true,
            recipes_keep_outputs: false,
        };
        let expected = [
            ("a-app", vec!["b-library", "a-app", "r-app.drv"]),
            ("b-library", vec![]),
            ("r-app.drv", vec![]),
            ("a-app-docs", vec![]),
        ];
        assert_eq!(kept(&read(by_default)), expected);
        let keeping_outputs = read(Rules {
            outputs_keep_recipes: false,
            recipes_keep_outputs: true,
        });
        let recipe = &kept(&keeping_outputs)[2];
        assert_eq!(*recipe, ("r-app.drv", vec!["a-app", "a-app-docs"]));

        drop(writer);
        let set_mode = |mode| {
            let permissions = fs::Permissions::from_mode(mode);
            fs::set_permissions(folder.path(), permissions).unwrap();
        };
        set_mode(0o500);
        let at_rest = packages(&database, by_default);
        set_mode(0o700);
        assert_eq!(kept(&at_rest.unwrap()), expected);
    }

    #[test]
    fn roots_leave_out_generations_and_the_running_system() {
        let listing = r#""/nix/var/nix/profiles/system-7-link" -> /nix/store/s7
"/run/booted-system" -> /nix/store/s7
"/run/current-system" -> /nix/store/s8
"/nix/var/nix/profiles/system-profiles/test-1-link" -> /nix/store/test
"/home/user/a -> b/result" -> /nix/store/result
"{censored}" -> /nix/store/app
"{censored}" -> /nix/store/app
"#;
        let mut roots = roots(listing);
        roots.sort();
        assert_eq!(roots, ["app", "result", "test"]);
    }

    #[test]
    fn generations_come_from_their_numbered_links() {
        let folder = tempfile::tempdir().unwrap();
        for (name, target) in [
            ("system-9-link", "/nix/store/s9"),
            ("system-10-link", "/nix/store/s10"),
            ("system", "system-9-link"),
            ("default-1-link", "/nix/store/other"),
        ] {
            symlink(target, folder.path().join(name)).unwrap();
        }
        let (mut generations, current) = generations(folder.path()).unwrap();
        generations.sort_by_key(|generation| generation.number);
        let found: Vec<_> = generations
            .iter()
            .map(|generation| (generation.number, generation.system.as_str()))
            .collect();
        assert_eq!(found, [(9, "s9"), (10, "s10")]);
        assert_eq!(current, Some(9));
    }

    #[test]
    fn settings_are_read_by_their_whole_name() {
        let settings =
            "keep-derivations = true\nkeep-env-derivations = false\nkeep-outputs = false";
        let expected = Rules {
            outputs_keep_recipes: true,
            recipes_keep_outputs: false,
        };
        assert_eq!(rules(settings), expected);
    }
}
