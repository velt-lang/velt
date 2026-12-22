//! Std function bodies kept encoded until the check reaches them (`velt_sema::lazy_bodies`,
//! #5249): a reached body reports what the whole parse reports, at the same places; an
//! unreached one stays unchecked; a body a pass before the check reads is never kept.

mod common;

use velt_sema::lazy_bodies::keep_lazy;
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
            is_dependency: false,
            worker_class: Default::default(),
            extra: false,
            file,
            ast,
            imports: vec![],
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
