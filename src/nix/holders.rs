use std::collections::HashMap;

use super::{FEWEST_KEPT, Generation, Installed, Role, Share, Stay, installed::Packages};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holder {
    is_running: bool,
    is_protected: bool,
    is_elsewhere: bool,
    newest: Option<usize>,
    oldest: Option<usize>,
}

impl Holder {
    pub const OUTSIDE: Self = Self {
        is_running: false,
        is_protected: false,
        is_elsewhere: true,
        newest: None,
        oldest: None,
    };

    pub fn or(self, other: Self) -> Self {
        Self {
            is_running: self.is_running || other.is_running,
            is_protected: self.is_protected || other.is_protected,
            is_elsewhere: self.is_elsewhere || other.is_elsewhere,
            newest: self.newest.into_iter().chain(other.newest).min(),
            oldest: self.oldest.max(other.oldest),
        }
    }

    pub fn stay(self) -> Stay {
        if self.is_running || self.is_protected || self.is_elsewhere {
            return Stay::Always;
        }
        self.newest
            .map_or(Stay::Never, |newest| Stay::WhileKeeping(newest + 1))
    }

    pub fn share(self) -> Share {
        if self.is_running {
            Share::Running
        } else if self.is_elsewhere {
            Share::Elsewhere
        } else if self.newest.is_some() {
            Share::Generations
        } else {
            Share::Unused
        }
    }

    pub fn only_generation(self) -> Option<usize> {
        self.newest
            .filter(|_| self.newest == self.oldest && !self.is_elsewhere)
    }
}

pub struct Holdings {
    pub generations: Vec<Generation>,
    holders: HashMap<String, Holder>,
}

impl Holdings {
    pub fn new(installed: Installed) -> Self {
        let Installed {
            packages,
            mut generations,
            current,
            running,
            booted,
            roots,
        } = installed;
        generations.sort_by_key(|generation| std::cmp::Reverse(generation.number));
        let newest_of = |system: &Option<String>| {
            let system = system.as_ref()?;
            generations
                .iter()
                .position(|generation| generation.system == *system)
        };
        let (running_at, booted_at) = (newest_of(&running), newest_of(&booted));
        let described: Vec<_> = generations
            .iter()
            .enumerate()
            .map(|(position, generation)| {
                let role = if running_at == Some(position) {
                    Some(Role::Running)
                } else if booted_at == Some(position) {
                    Some(Role::Booted)
                } else {
                    None
                };
                Generation {
                    number: generation.number,
                    created: generation.created,
                    system: generation.system.clone(),
                    role,
                    is_protected: position < FEWEST_KEPT
                        || role.is_some()
                        || current == Some(generation.number),
                    alone: 0,
                }
            })
            .collect();

        let mut reach = Reach::new(&packages);
        reach.hold(
            running.iter().chain(&booted),
            Holder {
                is_running: true,
                ..Holder::default()
            },
        );
        reach.hold(&roots, Holder::OUTSIDE);
        for (position, generation) in generations.iter().enumerate() {
            let holder = Holder {
                is_protected: described[position].is_protected,
                newest: Some(position),
                oldest: Some(position),
                ..Holder::default()
            };
            reach.hold([&generation.system], holder);
        }
        let holders = reach.holders;
        Self {
            generations: described,
            holders: packages.names.into_iter().zip(holders).collect(),
        }
    }

    pub fn of(&self, package: &str) -> Holder {
        self.holders.get(package).copied().unwrap_or_default()
    }
}

struct Reach<'a> {
    packages: &'a Packages,
    positions: HashMap<&'a str, u32>,
    holders: Vec<Holder>,
    last_visit: Vec<u32>,
    visit: u32,
}

impl<'a> Reach<'a> {
    fn new(packages: &'a Packages) -> Self {
        let names = packages.names.iter().map(String::as_str);
        Self {
            packages,
            positions: names.zip(0..).collect(),
            holders: vec![Holder::default(); packages.names.len()],
            last_visit: vec![0; packages.names.len()],
            visit: 0,
        }
    }

    fn hold<'b>(&mut self, roots: impl IntoIterator<Item = &'b String>, holder: Holder) {
        self.visit += 1;
        let mut unvisited: Vec<_> = roots
            .into_iter()
            .filter_map(|root| self.positions.get(root.as_str()).copied())
            .collect();
        while let Some(package) = unvisited.pop() {
            let index = package as usize;
            if std::mem::replace(&mut self.last_visit[index], self.visit) == self.visit {
                continue;
            }
            self.holders[index] = self.holders[index].or(holder);
            unvisited.extend(&self.packages.keeps[index]);
        }
    }
}
