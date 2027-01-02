use super::{hash_and_files, hash_of, hash_of_module};
use crate::SourceModule;
use velt_syntax::ast::NodeId;

#[test]
fn a_hash_leaves_out_the_numbers_of_expressions_and_nothing_else() {
    assert_eq!(hash_of(&(NodeId(1), "a")), hash_of(&(NodeId(23), "a")));
    assert_ne!(hash_of(&(NodeId(1), "a")), hash_of(&(NodeId(1), "b")));
    // A string of that name hides nothing after it.
    assert_ne!(hash_of(&("NodeId", 1)), hash_of(&("NodeId", 2)));
    assert_ne!(hash_of(&"NodeId"), hash_of(&"NodeI"));
    assert_ne!(hash_of(&("NodeId", "(", 1)), hash_of(&("NodeId", "(", 2)));
    let at = velt_common::Span {
        file: velt_common::FileId(17),
        ..Default::default()
    };
    let places = (NodeId(3), Some(at), "FileId", 4);
    assert_eq!(hash_and_files(&places).1, [17]);
}

fn hash(src: &str) -> u64 {
    let file = velt_common::FileId(1);
    let (ast, diags) = velt_syntax::parse_file(file, src);
    assert!(diags.is_empty(), "{diags:?}");
    hash_of_module(&SourceModule {
        path: "main".into(),
        is_std: false,
        package: None,
        worker_class: Default::default(),
        extra: false,
        file,
        ast: ast.into(),
        imports: Default::default(),
        jsx_runtime: None,
        lazy_bodies: Default::default(),
    })
}

/// What a reload compares: a literal, a name, a type, and where each of them is.
#[test]
fn a_module_s_hash_tells_every_change_of_its_tree() {
    let base = "function f(a: number): number { return a + 1; }";
    let edits = [
        "function f(a: number): number { return a + 2; }",
        "function f(b: number): number { return b + 1; }",
        "function f(a: number): any    { return a + 1; }",
        "function f(a: number): number {  return a + 1;}",
        "function f(a: number): number { return a + 1; }\nf(1);",
    ];
    assert_eq!(hash(base), hash(base));
    let mut seen: Vec<u64> = edits.iter().map(|e| hash(e)).collect();
    seen.push(hash(base));
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), edits.len() + 1);
}
