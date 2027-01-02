//! Std function bodies kept encoded until the check reaches them (`velt_sema::lazy_bodies`,
//! #5249): a reached body reports what the whole parse reports, at the same places; an
//! unreached one stays unchecked; a body a pass before the check reads is never kept.

mod common;

use velt_sema::lazy_bodies::{keep_lazy, LazyBodies};
use velt_syntax::ast;

/// The probe's lazy module: re-exported by `velt/zzlazy`, which the program imports, so it is
/// checked only where the program reaches it.
const IMPL: &str = "\
export function bad(n: number): number {
  const s: string = n;
  return s.length;
}
export function good(n: number): number {
  return n + 1;
}
export function unused(n: number): number {
  const t: string = n;
  return 3;
}
";

const MAIN: &str = "\
import { bad, good } from \"velt/zzlazy\";
function main() {
  console.log(bad(1), good(2));
}
";

/// The program `MAIN` with the probe std modules, `IMPL`'s bodies kept encoded when `lazy`: the
/// rendered diagnostics, the unchecked definitions' names and how many bodies were kept.
fn check(impl_src: &str, lazy: bool) -> (String, Vec<String>, usize) {
    let mut l = common::programs::load_src(MAIN);
    let reexport = "export { bad, good } from \"velt/zzlazy/impl\";\n";
    let mut kept = 0;
    for (path, text) in [("std/zzlazy", reexport), ("std/zzlazy/impl", impl_src)] {
        let file = l.sm.add(format!("{path}.velt"), text.to_string());
        let (mut ast, diags) = velt_syntax::parse_file(file, text);
        assert!(diags.is_empty(), "parse errors in {path}");
        let lazy_bodies = match lazy {
            true => keep_lazy(&mut ast, file),
            false => Default::default(),
        };
        kept += lazy_bodies.len();
        l.modules.push(velt_sema::SourceModule {
            path: path.to_string(),
            is_std: true,
            package: None,
            worker_class: Default::default(),
            extra: false,
            file,
            ast: ast.into(),
            imports: Default::default(),
            jsx_runtime: None,
            lazy_bodies,
        });
    }
    let n = l.modules.len();
    l.modules[n - 2]
        .imports
        .push(("velt/zzlazy/impl".into(), "std/zzlazy/impl".into()));
    l.modules[l.root]
        .imports
        .push(("velt/zzlazy".into(), "std/zzlazy".into()));
    let (p, d) = velt_sema::check_with(&l.modules, l.root, Default::default());
    // The checked bodies went with their checks: the program holds none of their trees.
    let held: usize = l.modules.iter().map(|m| m.lazy_bodies.decoded()).sum();
    assert_eq!(held, 0, "decoded bodies held after the check");
    let mut unchecked: Vec<String> = p
        .map(|p| {
            (p.unchecked.iter())
                .filter_map(|d| match p.def(*d) {
                    velt_sema::hir::Def::Fn(f) => Some(f.name.clone()),
                    _ => None,
                })
                .filter(|n| n.starts_with("std/zzlazy"))
                .collect()
        })
        .unwrap_or_default();
    unchecked.sort();
    (l.render(&d), unchecked, kept)
}

#[test]
fn a_kept_body_reports_what_its_whole_parse_reports() {
    let (whole, whole_unchecked, none) = check(IMPL, false);
    let (lazy, lazy_unchecked, kept) = check(IMPL, true);
    assert_eq!(none, 0);
    assert_eq!(kept, 3, "every body of the probe is kept");
    assert!(
        whole.contains("error"),
        "the reached body's error is reported: {whole}"
    );
    assert!(
        whole.contains("zzlazy/impl.velt:2:"),
        "at its line: {whole}"
    );
    assert_eq!(lazy, whole, "the same diagnostics, at the same places");
    // With errors the check makes no program (so no unchecked list): the unreached body's own
    // error (line 9) is not reported either way.
    assert_eq!(lazy_unchecked, whole_unchecked);
    assert!(!whole.contains("impl.velt:9:"), "{whole}");
}

#[test]
fn a_decoded_body_is_shared_while_it_is_held_and_gone_after() {
    let file = velt_common::FileId(1);
    let (mut module, _) = velt_syntax::parse_file(file, IMPL);
    let lazy = keep_lazy(&mut module, file);
    let at = IMPL.find("{\n  const s").expect("the body of `bad`") as u32;
    let body = lazy.at(at).expect("kept");
    let first = body.block(file);
    assert_eq!((first.stmts.len(), lazy.decoded()), (2, 1));
    assert!(std::sync::Arc::ptr_eq(&first, &body.block(file)));
    drop(first);
    assert_eq!(lazy.decoded(), 0);
    assert_eq!(body.block(file).stmts.len(), 2, "decoded again");
}

/// The kept bodies of `src` (a std module), by function name.
fn kept_names(src: &str) -> Vec<String> {
    let file = velt_common::FileId(1);
    let (mut module, diags) = velt_syntax::parse_file(file, src);
    assert!(diags.is_empty());
    let lazy = keep_lazy(&mut module, file);
    (module.items.iter())
        .filter_map(|i| match &i.kind {
            ast::ItemKind::Function(f) if lazy.at(f.body.span.lo).is_some() => {
                assert!(f.body.stmts.is_empty(), "a kept body is empty in the AST");
                Some(f.sig.name.name.clone())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_body_a_pass_before_the_check_reads_is_not_kept() {
    let src = "\
export function kept(n: number): number { return [n].map((x) => x + 1)[0]; }
export function inferred(n: number) { return n; }
export async function later(n: number): Promise<number> { return n; }
export function nested(n: number): number { function twice(m: number): number { return 2 * m; } return twice(n); }
export function named(n: number): number { const f = (x: number) => x; return f(n); }
export function generic(n: number): number { const id = <T>(x: T): T => x; return n; }
export function empty(): void {}
";
    assert_eq!(kept_names(src), ["kept"]);
}

/// The bodies as a cache keeps them: each comes back where it was, whole, with what follows them
/// left; bytes cut short anywhere are none.
#[test]
fn kept_bodies_come_back_from_their_bytes() {
    let file = velt_common::FileId(1);
    let mut module = velt_syntax::parse_file(file, IMPL).0;
    let whole = velt_syntax::dump(&module);
    let mut bytes = keep_lazy(&mut module, file).to_bytes();
    assert_ne!(velt_syntax::dump(&module), whole);
    let end = bytes.len();
    for n in 0..end {
        assert!(LazyBodies::from_bytes(bytes[..n].to_vec()).is_none(), "{n}");
    }
    bytes.extend_from_slice(b"rest");
    let (back, all, at) = LazyBodies::from_bytes(bytes).expect("whole");
    assert_eq!((back.len(), &all[at..]), (3, &b"rest"[..]));
    back.put_back(&mut module, file);
    assert_eq!(velt_syntax::dump(&module), whole);
}
