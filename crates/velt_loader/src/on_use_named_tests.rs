//! std's list of the on-use words each file names ([`super`]).

use super::*;

const LIST: &str = "# A comment.\nwords KEY\nprelude/a.velt AKEY tick late\nlang/b.ts BKEY\n";

fn list_for(all: &[String], a: &str, b: &str) -> String {
    LIST.replace("AKEY", &source_key(a))
        .replace("BKEY", &source_key(b))
        .replace(" KEY", &format!(" {}", words_key(all)))
}

#[test]
fn an_entry_is_used_only_for_the_contents_it_was_made_from() {
    let all = vec!["tick".to_string(), "late".to_string()];
    let named = Named::read(&list_for(&all, "a", "b"), &all);
    assert_eq!(named.get("prelude/a.velt", "a"), Some(&all[..]));
    assert_eq!(named.get("lang/b.ts", "b"), Some(&[][..]));
    assert_eq!(named.get("prelude/a.velt", "a2"), None, "edited");
    assert_eq!(named.get("prelude/c.velt", "a"), None, "not listed");
}

#[test]
fn a_list_made_for_other_words_is_not_used() {
    let all = vec!["tick".to_string(), "late".to_string()];
    let other = vec!["tick".to_string()];
    let named = Named::read(&list_for(&all, "a", "b"), &other);
    assert_eq!(named.get("prelude/a.velt", "a"), None);
    let named = Named::read("", &all);
    assert_eq!(named.get("prelude/a.velt", "a"), None, "no list");
}

#[test]
fn a_path_under_the_std_root_is_listed_with_slashes() {
    let std = Path::new("/s/std");
    let file = std.join("lang").join("hooks").join("x.velt");
    assert_eq!(list_path(std, &file).as_deref(), Some("lang/hooks/x.velt"));
    assert_eq!(list_path(std, Path::new("/elsewhere/x.velt")), None);
}

/// std's own list: made from std as it is, it lists every source. Not required to be current
/// (precheck rewrites it); a stale entry only costs a scan, which this test prints.
#[test]
fn std_s_list_of_named_words_reads_back() {
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let (text, files) = render_list(&std).unwrap();
    let all = on_use_words(&std).unwrap();
    let named = Named::read(&text, &all);
    assert!(files > 500, "{files}");
    assert_eq!(named.files.len(), files);
    let r = refresh(&std, false).unwrap();
    println!(
        "std/{NAMED_LIST}: {} files, {} entries stale",
        r.files, r.stale
    );
}
