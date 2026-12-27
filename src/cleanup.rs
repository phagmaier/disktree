use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub enum Refusal {
    OutsideHome,
    Protected,
    AnotherFilesystem,
    BehindLink,
}

#[derive(Debug)]
pub enum Problem {
    Refused(Refusal),
    Changed,
    Gone,
    Failed(io::Error),
}

#[derive(Debug)]
pub struct Skipped {
    pub path: PathBuf,
    pub problem: Problem,
}

#[derive(Debug)]
pub struct Reviewed {
    pub path: PathBuf,
}

#[derive(Debug)]
pub struct Trashed {
    pub original: PathBuf,
}

#[derive(Debug, Default)]
pub struct Moved {
    pub trashed: Vec<Trashed>,
    pub skipped: Vec<Skipped>,
}

pub struct Home {
    pub folder: PathBuf,
}

impl Home {
    pub fn at(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn review(&self, item: &Path) -> Result<Reviewed, Problem> {
        Ok(Reviewed { path: item.into() })
    }

    pub fn move_to_trash(&self, _items: &[Reviewed]) -> Moved {
        Moved::default()
    }

    pub fn undo(&self, _items: &[Trashed]) -> Vec<Skipped> {
        Vec::new()
    }

    pub fn review_trash(&self) -> io::Result<Vec<Reviewed>> {
        Ok(Vec::new())
    }

    pub fn empty_trash(&self, _items: &[Reviewed]) -> Vec<Skipped> {
        Vec::new()
    }
}
