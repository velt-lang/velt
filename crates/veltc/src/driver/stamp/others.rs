//! A stamp's text made of entries that are known already, and one written for another place
//! (`commands/check_kept/elsewhere.rs`).

use std::fmt::Write as _;

use velt_build_cache::Key;

use super::{dir_table, expand, write_entries, HEADER};

/// The first lines of a stamp of `key`, before its directories.
fn compose_header(key: &Key, objects: usize) -> String {
    let key = key.hex();
    format!("{HEADER}\nkey {key}\nobjects {objects}\noutside -\nc-libs \n")
}

/// A stamp of `key` with `objects` (a count its maker gives meaning to) and `entries` (lines as
/// [`super::render`] writes them), which [`super::still_valid`] checks like a build's.
pub(crate) fn compose(key: &Key, objects: usize, entries: &[String]) -> String {
    let mut s = compose_header(key, objects);
    let lines: Vec<(&str, &str)> = entries.iter().filter_map(|l| l.split_once('\t')).collect();
    write_entries(&mut s, &lines);
    s
}

/// Stamp `text` as one of `key`: the entries in a directory that `stays` holds for as they are, unread (most
/// are std's), and what `make` has for all others, whole ones. `None` as [`entry_lines`], or where it has none.
pub(crate) fn with_others(
    text: &str,
    key: &Key,
    stays: &dyn Fn(&str) -> bool,
    make: impl FnOnce(Vec<String>) -> Option<Vec<String>>,
) -> Option<String> {
    let mut lines = text.lines();
    let _header: Vec<&str> = lines.by_ref().take(5).collect();
    let (dirs, first) = dir_table(&mut lines);
    let stay: Vec<bool> = dirs.iter().map(|dir| stays(dir)).collect();
    let mut s = String::with_capacity(text.len());
    s.push_str(&compose_header(key, 0));
    for (dir, stays) in dirs.iter().zip(&stay) {
        // The number of each is its place.
        let _ = writeln!(s, "d {}", if *stays { dir } else { "-" });
    }
    let (mut count, mut others, mut end) = (0, vec![], None);
    for line in first.into_iter().chain(lines) {
        if let Some(n) = line.strip_prefix("end ") {
            end = n.parse::<usize>().ok();
            break;
        }
        let (head, path) = line.split_once('\t')?;
        let number = path.strip_prefix('~').and_then(|p| p.split_once('/'));
        let number = number.and_then(|(n, _)| n.parse::<usize>().ok());
        if number.is_some_and(|n| stay.get(n) == Some(&true)) {
            s.push_str(line);
            s.push('\n');
            count += 1;
        } else {
            others.push(format!("{head}\t{}", expand(path, &dirs)?));
        }
    }
    (end == Some(count + others.len())).then_some(())?;
    let others = make(others)?;
    for line in &others {
        s.push_str(line);
        s.push('\n');
    }
    let _ = writeln!(s, "end {}", count + others.len());
    Some(s)
}
