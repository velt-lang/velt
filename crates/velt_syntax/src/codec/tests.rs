use std::path::{Path, PathBuf};

use velt_common::{FileId, Span};

use super::*;
use crate::{dump, parse_file, parse_ts_file};

fn parse(file: FileId, src: &str, ts: bool) -> ast::Module {
    if ts {
        parse_ts_file(file, src).0
    } else {
        parse_file(file, src).0
    }
}

/// Encoded in one file id and decoded in another, `src` comes out as a parse in the other.
fn round_trips(src: &str, ts: bool) {
    let bytes = encode_module(&parse(FileId(3), src, ts), FileId(3));
    let decoded = decode_module(&bytes, FileId(9)).expect("decodes");
    assert_eq!(dump(&decoded), dump(&parse(FileId(9), src, ts)));
}

const SAMPLE: &str = r#"
@a @ns.b("k", 1) export class Decorated<T> {
  @c field: T[] = [];
  constructor(@d private p: i64) {}
  @e() m(@f x: i64): i64 { return x; }
}
@g(1) enum DecoratedEnum { A }
@h([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, -16]) function packed(@h({ xs: [0.5, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15] }) a: i64) {}
export declare decorator function g(a: i64 = 3): Repeatable<TypeDecorator | FieldDecorator>;
import { a, type B as C } from "velt/x";
import * as ns from "./y";
import dflt, { other } from "./w";
import dflt2, * as ns2 from "./w2";
import type * as typesOnly from "./v";
export * from "./z";
export { q } from "./q";
// @ts-ignore
declare function ext(a: i64): void;
declare c("c", { errno: true }) function pread(fd: i32, n: usize): isize;
export declare host("m") function hostFn(s: string): HostRef | null;
export struct P { x: f64, y: f64; len(): f64 { return Math.sqrt(this.x ** 2 + this.y ** 2); } }
abstract class K<T extends A & B = D> extends Base<T> implements I {
  static #n = 1n;
  private readonly f?: string | null = null;
  protected constructor(public v: T) { super(); }
  get g(): number { return 1.5e3; }
  set g(x: number) {}
  *[Symbol.iterator](): Iterator<T> { yield* this.xs; }
}
interface I { m(): void; (x: number): string; new (s: string): I; readonly [k: string]: unknown }
enum E { A = 1, B, C = "c" }
type M<T> = { readonly [K in keyof T as `get${K & string}`]?: T[K] };
type Cond<T> = T extends (infer U)[] ? U : [T, ...T[], T?];
type F = <T>(x: T, ...r: T[]) => T throws Error;
type Ctor = abstract new () => object;
namespace N.Inner { export type Q = typeof ns.f; }
declare global { var g: number; }
declare module "velt/other" { interface X { y: 1 | -2 | "s" | true | undefined | void } }
extend<T> Array<T> { first(): T | null { return this.length > 0 ? this[0] : null; } }
function* gen(this: Foo, [a, b = 2]: [i32, i32], { c, d: { e } }: O, ...rest: string[]): Iterable<i32> {
  outer: for (let i = 0; i < 10; i++) { if (i % 2 == 0) continue outer; else break; }
  for await (const [k, v] of m) { await k; }
  for (const x of xs) { switch (x) { case 1: case 2: break; default: throw new Error(`e${x}!`); } }
  do { x >>>= 1; x ??= y; } while (!(x instanceof Y) && typeof x !== "string");
  try { f?.(a)?.b?.[c]!; } catch (e) { void delete r[k]; } finally { --x; x++; }
  m[a[i], b[j, k]] += n?.[i, j];
  const o = { a, b: 1, ...c, m() { return this; } };
  const p = Point { x: 1, y: 2 };
  let [h, , ...t] = xs as number[];
  using r = res();
  const big = 340282366920938463463374607431768211455u128;
  const nan = 0.1 + 2e-308;
  const arrow = async <T,>(x?: T, y: number = 2): Promise<T> => { return x!; };
  const fx = function* named() { yield; };
  const re = /a+b/gi;
  return 1;
}
const el = <div class="a" {...p} on:click={() => 1}><a.b />text{x}{...ys}<></></div>;
"#;

/// The sample's decorators hold packed arrays of numbers, as an argument and in an object.
#[test]
fn the_sample_packs_arrays_in_decorators() {
    let m = parse(FileId(1), SAMPLE, false);
    let packed = |e: &ast::Expr| matches!(e.kind, ast::ExprKind::NumArray(_));
    let func = m.items.iter().find_map(|i| match &i.kind {
        ast::ItemKind::Function(f) if f.sig.name.name == "packed" => Some(f),
        _ => None,
    });
    let func = func.expect("the sample has `packed`");
    let ast::ExprKind::Call { args, .. } = &func.sig.decorators[0].expr.kind else {
        panic!("a call");
    };
    assert!(packed(&args[0]));
    let ast::ExprKind::Call { args, .. } = &func.sig.params[0].decorators[0].expr.kind else {
        panic!("a call");
    };
    let ast::ExprKind::Object(props) = &args[0].kind else {
        panic!("an object");
    };
    assert!(matches!(&props[0], ast::ObjectProp::KeyValue(_, v) if packed(v)));
}

#[test]
fn every_kind_of_node_round_trips() {
    round_trips(SAMPLE, false);
    round_trips(
        "let x = <T>y;\nfunction f(a: string): A;\nfunction f(a: any) {}\n",
        true,
    );
    round_trips("", false);
    round_trips("export default @a class C { @b f = 1; }\n", false);
    round_trips("@a export default class {}\n", false);
    round_trips(
        "export default function f(a: string): string;\n@a export default function f(a: any) {}\n",
        false,
    );
}

/// What the `Import` literals of the desugarings say, and that the encoding keeps what parsed
/// ones say instead.
#[test]
fn an_import_keeps_how_it_was_written() {
    let flags = |src: &str| -> Vec<(bool, bool)> {
        let parsed = parse(FileId(3), src, false);
        let decoded = decode_module(&encode_module(&parsed, FileId(3)), FileId(3)).unwrap();
        let flags = |m: &ast::Module| -> Vec<(bool, bool)> {
            (m.items.iter())
                .filter_map(|item| match &item.kind {
                    ast::ItemKind::Import(i) => Some((i.default_import, i.type_only)),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(flags(&parsed), flags(&decoded), "{src}");
        flags(&parsed)
    };
    assert_eq!(flags("import d from \"./a\";"), [(true, false)]);
    assert_eq!(flags("import type * as t from \"./a\";"), [(false, true)]);
    assert_eq!(flags("import { a } from \"./a\";"), [(false, false)]);
    // `export { C as default }`, after a decorated class on either side of `export`.
    assert_eq!(flags("export default @d class C {}"), [(false, false)]);
    assert_eq!(flags("@d export default class C {}"), [(false, false)]);
}

#[test]
fn spans_of_another_file_keep_their_file() {
    let mut m = parse(FileId(3), "const a = 1;", false);
    m.span.file = FileId(42);
    let bytes = encode_module(&m, FileId(3));
    let decoded = decode_module(&bytes, FileId(5)).unwrap();
    assert_eq!(decoded.span.file, FileId(42));
    assert_eq!(decoded.items[0].span.file, FileId(5));
}

/// `Span::DUMMY` is file 0's: a module encoded as file 0 still keeps it apart from its own
/// spans, so it does not become a real span of the file the module is decoded for.
#[test]
fn a_dummy_span_stays_dummy() {
    for file in [FileId(0), FileId(3)] {
        let mut m = parse(file, "const a = 1;", false);
        m.items[0].span = Span::DUMMY;
        let decoded = decode_module(&encode_module(&m, file), FileId(7)).unwrap();
        assert_eq!(decoded.items[0].span, Span::DUMMY);
        assert_eq!(decoded.span.file, FileId(7));
    }
}

#[test]
fn damaged_values_decode_to_none() {
    let bytes = encode_module(&parse(FileId(1), SAMPLE, false), FileId(1));
    // Every value cut short.
    for n in 0..bytes.len() {
        assert!(
            decode_module(&bytes[..n], FileId(1)).is_none(),
            "cut at {n}"
        );
    }
    // Trailing bytes, and another format.
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(decode_module(&longer, FileId(1)).is_none());
    let mut other = bytes.clone();
    other[7] ^= 1;
    assert!(decode_module(&other, FileId(1)).is_none());
    // Flipped bytes never panic (a different module or `None`).
    for i in (FORMAT.len()..bytes.len()).step_by(7) {
        let mut b = bytes.clone();
        b[i] ^= 0xa5;
        let _ = decode_module(&b, FileId(1));
    }
    // A length far beyond the value, and nesting deeper than any parse.
    let mut huge = FORMAT.to_vec();
    huge.extend_from_slice(&[0xff, 0xff, 0xff, 0xff, 0x0f]);
    assert!(decode_module(&huge, FileId(1)).is_none());
    let too_deep = crate::with_parser_stack(|| {
        let mut m = parse(FileId(1), "const a = 1;", false);
        let ast::ItemKind::Var(v) = &mut m.items[0].kind else {
            panic!("a var")
        };
        let mut e = v.init.take().unwrap();
        for _ in 0..MAX_DEPTH {
            let (id, span) = (e.id, e.span);
            let kind = ast::ExprKind::Paren(Box::new(e));
            e = ast::Expr { id, kind, span };
        }
        v.init = Some(e);
        decode_module(&encode_module(&m, FileId(1)), FileId(1)).is_none()
    });
    assert!(too_deep);
}

fn std_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
    entries.sort_by_key(|e| e.path());
    for e in entries {
        let path = e.path();
        if path.is_dir() {
            std_files(&path, out);
        } else if path
            .extension()
            .is_some_and(|x| x == "velt" || x == "ts" || x == "tsx")
        {
            out.push(path);
        }
    }
}

/// Every file of the standard library decodes to the module a parse gives, spans included.
#[test]
fn every_std_file_round_trips() {
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let mut files = vec![];
    std_files(&std, &mut files);
    assert!(files.len() > 100, "found {} std files", files.len());
    crate::with_parser_stack(|| {
        for path in &files {
            let src = std::fs::read_to_string(path).unwrap();
            let ts = path.extension().is_some_and(|x| x == "ts");
            let bytes = encode_module(&parse(FileId(3), &src, ts), FileId(3));
            let decoded = decode_module(&bytes, FileId(4));
            let decoded = decoded.unwrap_or_else(|| panic!("{} decodes", path.display()));
            let parsed = parse(FileId(4), &src, ts);
            assert!(dump(&decoded) == dump(&parsed), "{}", path.display());
        }
    });
}

/// A program is held as these through all of its check, and what the source generators write beside
/// it: a variant with more in it goes behind a pointer (#7066).
#[test]
fn the_nodes_a_program_is_made_of_stay_small() {
    use crate::ast::{Expr, Stmt, TypeExpr};
    assert!(std::mem::size_of::<Expr>() <= 128);
    assert!(std::mem::size_of::<TypeExpr>() <= 80);
    assert!(std::mem::size_of::<Stmt>() <= 208);
}

/// One declaration encodes on its own and comes back the same, in the decoding file.
#[test]
fn a_declaration_round_trips_as_a_fragment() {
    let src = "type Pair<T = number> = { a: T; b: T[] };\n\
               function f(x: number, ...rest: string[]): number { return x; }\n";
    let file = FileId(3);
    let (module, errors) = crate::parse_file(file, src);
    assert!(errors.is_empty(), "{errors:?}");
    for item in &module.items {
        match &item.kind {
            ast::ItemKind::TypeAlias(a) => {
                let bytes = crate::encode_fragment(a, file, &mut |f| f.0);
                let back: ast::TypeAlias =
                    crate::decode_fragment(&bytes, file, &[]).expect("decodes");
                assert_eq!(format!("{back:?}"), format!("{a:?}"));
                assert!(crate::decode_fragment::<ast::TypeAlias>(
                    &bytes[..bytes.len() - 1],
                    file,
                    &[]
                )
                .is_none());
            }
            ast::ItemKind::Function(f) => {
                let bytes = crate::encode_fragment(f, file, &mut |f| f.0);
                let back: ast::FnDecl = crate::decode_fragment(&bytes, file, &[]).expect("decodes");
                assert_eq!(format!("{back:?}"), format!("{f:?}"));
            }
            _ => {}
        }
    }
}

/// A fragment is refused with bytes after it, as when cut; a span of another file than the
/// node's is stored as the number the caller gives that file, and decoded as the file the
/// caller has at that number.
#[test]
fn a_fragment_is_whole_and_its_other_files_are_the_caller_s() {
    let file = FileId(3);
    let (mut module, errors) = crate::parse_file(file, "type A = { x: number };\n");
    assert!(errors.is_empty(), "{errors:?}");
    let ast::ItemKind::TypeAlias(alias) = &mut module.items[0].kind else {
        panic!("a type alias");
    };
    alias.ty.span.file = FileId(9);
    let mut asked = vec![];
    let bytes = crate::encode_fragment(&*alias, file, &mut |f| {
        asked.push(f);
        1
    });
    assert_eq!(asked, [FileId(9)], "only the other file is asked for");
    let table = [FileId(40), FileId(41)];
    let back: ast::TypeAlias = crate::decode_fragment(&bytes, FileId(30), &table).expect("decodes");
    assert_eq!(back.name.span.file, FileId(30));
    assert_eq!(back.ty.span.file, FileId(41));
    // A number the table lacks, bytes after the node, a cut node.
    assert!(crate::decode_fragment::<ast::TypeAlias>(&bytes, FileId(30), &table[..1]).is_none());
    let mut more = bytes.clone();
    more.push(0);
    assert!(crate::decode_fragment::<ast::TypeAlias>(&more, FileId(30), &table).is_none());
    let cut = &bytes[..bytes.len() - 1];
    assert!(crate::decode_fragment::<ast::TypeAlias>(cut, FileId(30), &table).is_none());
}
