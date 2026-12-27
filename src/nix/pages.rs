use std::{fs::File, io, os::unix::fs::FileExt};

use super::readahead::Piece;

const INNER_TABLE_PAGE: u8 = 0x05;
const DATABASE_HEADER: usize = 100;
const INNER_PAGE_HEADER: usize = 12;
const DEEPEST_TABLE: usize = 16;

pub fn table_pages(file: &File, page_size: u64, first_page: u32) -> io::Result<Vec<Piece>> {
    let mut pages = vec![first_page];
    let mut level = vec![first_page];
    for _ in 0..DEEPEST_TABLE {
        let Some(&first) = level.first() else { break };
        if inner_children(file, page_size, first)?.is_empty() {
            break;
        }
        let mut below = Vec::new();
        for page in level {
            below.extend(inner_children(file, page_size, page)?);
        }
        pages.extend(&below);
        level = below;
    }
    Ok(pages
        .into_iter()
        .map(|page| piece(page_size, page))
        .collect())
}

fn piece(page_size: u64, page: u32) -> Piece {
    Piece {
        start: u64::from(page).saturating_sub(1) * page_size,
        length: page_size,
    }
}

fn inner_children(file: &File, page_size: u64, page: u32) -> io::Result<Vec<u32>> {
    let mut bytes = vec![0; page_size as usize];
    file.read_exact_at(&mut bytes, piece(page_size, page).start)?;
    let header = if page == 1 { DATABASE_HEADER } else { 0 };
    if bytes.get(header) != Some(&INNER_TABLE_PAGE) {
        return Ok(Vec::new());
    }
    let short = |at: usize| {
        let found = bytes.get(at..at + 2)?;
        Some(usize::from(u16::from_be_bytes(found.try_into().ok()?)))
    };
    let number = |at: usize| {
        let found = bytes.get(at..at + 4)?;
        Some(u32::from_be_bytes(found.try_into().ok()?))
    };
    let count = short(header + 3).unwrap_or(0);
    let cells = (0..count).filter_map(|cell| short(header + INNER_PAGE_HEADER + cell * 2));
    let children = cells.filter_map(number);
    Ok(children.chain(number(header + 8)).collect())
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;

    #[test]
    fn every_page_of_a_table_is_found_and_no_other() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("db.sqlite");
        let database = Connection::open(&path).unwrap();
        database
            .execute_batch(
                "PRAGMA page_size = 512;
                CREATE TABLE wanted (id integer primary key, text text);
                CREATE TABLE other (id integer primary key, text text);
                CREATE TABLE small (id integer primary key);
                WITH RECURSIVE counted(n) AS
                    (SELECT 1 UNION ALL SELECT n + 1 FROM counted WHERE n < 20000)
                INSERT INTO wanted SELECT n, 'row number ' || n FROM counted;
                INSERT INTO other SELECT * FROM wanted;",
            )
            .unwrap();
        let file = File::open(&path).unwrap();
        let starts = |name: &str| {
            let query = "SELECT rootpage FROM sqlite_schema WHERE name = ?1";
            let first = database.query_row(query, [name], |row| row.get(0)).unwrap();
            let mut starts: Vec<_> = table_pages(&file, 512, first)
                .unwrap()
                .into_iter()
                .map(|piece| piece.start)
                .collect();
            starts.sort();
            starts
        };
        let (wanted, other) = (starts("wanted"), starts("other"));
        assert_eq!(starts("small").len(), 1);
        assert_eq!(wanted.len(), other.len());
        let mut all = [wanted, other, starts("small"), vec![0]].concat();
        all.sort();
        let file_pages = file.metadata().unwrap().len() / 512;
        let expected: Vec<_> = (0..file_pages).map(|page| page * 512).collect();
        assert_eq!(all, expected);
    }
}
