//! `T | undefined | null` is an option in an option. What asks of casts, views and the writes through
//! them takes off both with `Ctx::present`: with one taken off by hand (`opt_payload(t).unwrap_or(t)`)
//! such a type was no object to one question and one to the next, and its object was copied.

use std::path::{Path, PathBuf};

/// The files of those questions, and the folders.
const OF: &[&str] = &[
    "class_views.rs",
    "deleted_props.rs",
    "object_view_demand.rs",
    "object_views.rs",
    "record_cast_views",
    "record_cast_views.rs",
    "view_classes.rs",
    "view_generic_casts.rs",
    "view_refusal",
    "view_refusal.rs",
];

fn files(at: &Path, out: &mut Vec<PathBuf>) {
    match at.is_dir() {
        true => std::fs::read_dir(at)
            .expect("a folder")
            .for_each(|e| files(&e.expect("an entry").path(), out)),
        false => out.push(at.to_path_buf()),
    }
}

#[test]
fn what_asks_of_views_takes_off_both_nothings() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = vec![];
    OF.iter().for_each(|f| files(&src.join(f), &mut all));
    assert!(all.len() > OF.len());
    let mut found = vec![];
    for f in &all {
        let text = std::fs::read_to_string(f).expect("a source file");
        // (`opt_payload(t).unwrap_or(t)`, also over two lines.)
        let text: String = text.split_whitespace().collect();
        for after in text.split("opt_payload(").skip(1) {
            let of = after.split(')').next().unwrap_or("");
            if after[of.len()..].starts_with(&format!(").unwrap_or({of})")) {
                found.push(format!("{}: opt_payload({of})", f.display()));
            }
        }
    }
    assert!(found.is_empty(), "use `Ctx::present`: {found:#?}");
}
