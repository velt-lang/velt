//! Formats every `.velt` file of the repository (goldens, std) and checks the formatter's
//! guarantees: the output parses to the same AST, keeps every comment, and is a fixed point.

mod common;

use std::path::PathBuf;

use common::{changed_files, check, corpus, parses, root};
use velt_fmt::format_source;

/// The formatter's guarantees for the corpus files of one part (see [`corpus_parts!`]).
fn check_part(part: usize) {
    let files = parts(corpus()).swap_remove(part);
    let only_changed = std::env::var("VELT_FMT_CORPUS").is_ok_and(|v| v == "changed");
    assert!(
        only_changed || !files.is_empty(),
        "too few .velt files found under tests/golden, std and fuzz/seeds"
    );
    let mut failures = vec![];
    let mut formatted = 0;
    for path in &files {
        let src = std::fs::read_to_string(path).unwrap();
        if !parses(&src) {
            assert!(
                format_source(&src).is_err(),
                "{}: accepted a parse error",
                path.display()
            );
            continue;
        }
        if velt_syntax::first_this_param(&src).is_some() {
            assert!(
                format_source(&src).is_err(),
                "{}: formatted a file with a `this` parameter",
                path.display()
            );
            continue;
        }
        formatted += 1;
        if let Err(msg) = check(&src) {
            failures.push(format!("{}: {msg}", path.display()));
        }
    }
    assert!(only_changed || formatted > 0);
    assert!(failures.is_empty(), "\n{}\n", failures.join("\n\n"));
}

/// The files dealt out to the parts, largest first, each to the part with the fewest bytes so far:
/// a few tables in std are as large as hundreds of goldens.
fn parts(files: Vec<PathBuf>) -> Vec<Vec<PathBuf>> {
    let mut sized: Vec<(u64, PathBuf)> = files
        .into_iter()
        .map(|f| (std::fs::metadata(&f).unwrap().len(), f))
        .collect();
    sized.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut parts = vec![(0, vec![]); PARTS];
    for (size, file) in sized {
        let (bytes, files) = parts.iter_mut().min_by_key(|(bytes, _)| *bytes).unwrap();
        *bytes += size;
        files.push(file);
    }
    parts.into_iter().map(|(_, files)| files).collect()
}

/// One test for each part of the corpus, so that a parallel test runner runs them side by side and
/// the shards of a train share them: in one test the corpus took 522 s of a macOS shard on
/// 2026-12-23.
macro_rules! corpus_parts {
    ($($name:ident = $part:literal),*) => {
        const PARTS: usize = [$($part),*].len();

        $(
            #[test]
            fn $name() {
                check_part($part);
            }
        )*
    };
}

corpus_parts!(
    corpus_is_idempotent_and_preserves_ast_and_comments_0 = 0,
    corpus_is_idempotent_and_preserves_ast_and_comments_1 = 1,
    corpus_is_idempotent_and_preserves_ast_and_comments_2 = 2,
    corpus_is_idempotent_and_preserves_ast_and_comments_3 = 3,
    corpus_is_idempotent_and_preserves_ast_and_comments_4 = 4,
    corpus_is_idempotent_and_preserves_ast_and_comments_5 = 5,
    corpus_is_idempotent_and_preserves_ast_and_comments_6 = 6,
    corpus_is_idempotent_and_preserves_ast_and_comments_7 = 7
);

#[test]
fn every_corpus_file_is_in_one_part() {
    let files = corpus();
    let parts = parts(files.clone());
    assert_eq!(parts.len(), PARTS);
    let mut dealt = parts.concat();
    dealt.sort();
    assert_eq!(dealt, files);
}

/// A change's list: the files that still exist, relative to the workspace root.
#[test]
fn the_changed_corpus_is_the_listed_files_that_exist() {
    let files =
        changed_files(" tests/golden/m1/hello.velt, ,tests/golden/deleted_by_the_change.velt");
    assert_eq!(files, [root().join("tests/golden/m1/hello.velt")]);
}
