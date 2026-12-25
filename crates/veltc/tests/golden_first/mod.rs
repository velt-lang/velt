//! The goldens a change adds or edits are checked before the others of their shard: in a merge
//! train one that fails then shows minutes after the build, not at the end of the shard.
//! `VELT_CHANGED_TESTS` lists them (crates/xtask/src/changed_first.rs; its other entries name
//! tests).

use std::path::PathBuf;

/// Moves the listed goldens of `files` (path and path in the checkout) to the front and returns
/// how many there are. Both parts keep their order, and none is added or left out.
pub fn move_changed_to_front(files: &mut [(PathBuf, String)]) -> usize {
    let list = std::env::var("VELT_CHANGED_TESTS").unwrap_or_default();
    move_listed_to_front(files, &list)
}

fn move_listed_to_front(files: &mut [(PathBuf, String)], list: &str) -> usize {
    let listed = |rel: &str| {
        let rel = rel.replace('\\', "/");
        list.split(',')
            .map(str::trim)
            .any(|entry| entry == rel || entry.ends_with('/') && rel.starts_with(entry))
    };
    files.sort_by_cached_key(|(_, rel)| !listed(rel));
    files.iter().take_while(|(_, rel)| listed(rel)).count()
}

#[test]
fn the_listed_goldens_come_first_and_none_is_lost() {
    let paths = [
        "g/a.velt",
        "g/b.velt",
        "g\\c.velt",
        "g/d/e.velt",
        "g/f.velt",
    ];
    let mut files: Vec<_> = paths.map(|p| (PathBuf::from(p), p.to_string())).into();
    let order = |files: &[(PathBuf, String)]| files.iter().map(|f| f.1.clone()).collect::<Vec<_>>();
    assert_eq!(move_listed_to_front(&mut files, ""), 0);
    assert_eq!(order(&files), paths);
    let list = "test:veltc::units,g/d/,g/c.velt,g/gone.velt,g/f";
    assert_eq!(move_listed_to_front(&mut files, list), 2);
    assert_eq!(
        order(&files),
        [
            "g\\c.velt",
            "g/d/e.velt",
            "g/a.velt",
            "g/b.velt",
            "g/f.velt"
        ]
    );
}
