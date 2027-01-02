//! A read of a record never makes its map (std/prelude/record.velt field 0, `Map<K, V> | null`):
//! the record may be a parameter its callee promises not to write (`readonly`, `frozen`), whose
//! field a release build does not read again after the call. The map is made by `Record[RECORD_MAP]` alone, so the check is who
//! calls it: in the VIR of a program with every kind of read of a record, and with writes, only
//! the methods that write one.

mod no_window;
mod test_dir;

/// Reads of records with no map, through borrows: get, `in`, keys, values, entries, `for...in`,
/// spread, rest, equality, JSON, inspection, text, `any` (get, `in`, keys, JSON, spread), views;
/// and a write, a delete, `Object.assign`, `Object.create(null)`.
const SRC: &str = r#"
import { expect } from "velt/test";

function reads(r: Record<string, number>, k: string): string {
  const out = [`${r[k]} ${k in r} ${Object.keys(r).length} ${Object.values(r).length}`];
  for (const key in r) {
    out.push(key);
  }
  for (const [key, v] of Object.entries(r)) {
    out.push(`${key}${v}`);
  }
  const copy = { ...r };
  const { a, ...rest } = r;
  out.push(JSON.stringify(r), JSON.stringify(copy), JSON.stringify(rest), `${a} ${r}`);
  return out.join(" ");
}
function anys(x: any, k: string): string {
  const copy = { ...x };
  return `${x[k]} ${k in x} ${Object.keys(x).length} ${JSON.stringify(x)} ${JSON.stringify(copy)}`;
}
function same(a: Record<string, number>, b: Record<string, number>) {
  expect(a).toEqual(b);
}
const none: Record<string, number> = {};
const other: Record<string, number> = {};
same(none, other);
console.log(reads(none, "a"), anys(none, "a"), none);
other[`k${1}`] = 1;
delete other.k2;
Object.assign(other, none);
const bare: Record<string, number> = Object.create(null);
console.log(reads(other, "k1"), anys(other, "k1"), `k${1}` in bare);
"#;

/// The methods that write a record, by a part of their symbols.
const WRITERS: [&str; 6] = [
    "Symbol_28recordSet_29",
    "Symbol_28recordPut_29",
    "Symbol_28recordExtend_29",
    "Symbol_28recordUnshape_29",
    "Symbol_28recordMarkNullProto_29",
    "Symbol_28recordExtendFrom_29",
];

fn vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn only_a_write_makes_a_records_map() {
    let v = vir(SRC);
    let mut caller = "";
    let mut callers = vec![];
    for l in v.lines() {
        if l.starts_with("fn#") {
            caller = l;
        } else if l.contains("call ") && l.contains("Symbol_28recordMap_29") {
            callers.push(caller.split('(').next().unwrap_or(caller));
        }
    }
    assert!(
        !callers.is_empty(),
        "no write makes a map: the check reads the wrong name"
    );
    let reads: Vec<_> = (callers.iter())
        .filter(|c| !WRITERS.iter().any(|w| c.contains(w)))
        .collect();
    assert!(
        reads.is_empty(),
        "these make a record's map to read it: {reads:#?}"
    );
}

/// How many counts the functions of `vir` whose symbols have `name` in them take (`<object> - 8`).
fn counts(vir: &str, name: &str) -> usize {
    let of = |f: &&str| f.lines().next().is_some_and(|head| head.contains(name));
    let found: Vec<&str> = vir.split("\nfn#").filter(of).collect();
    assert!(!found.is_empty(), "no function {name}");
    found.iter().map(|f| f.matches(", -8_i64").count()).sum()
}

/// What an `any` holds may have a `[Symbol.dispose]` that writes the record, or the field, that is being
/// read, which then needs a count. Only a program that has such a class takes it.
#[test]
fn a_read_beside_an_any_counts_only_where_a_dispose_may_write() {
    const SRC: &str = r#"class Part { text = "part"; }
class Holder {
  part: Part = new Part();
  old: Part | null = null;
  any: any = null;
  replace(): void { this.old = this.part; this.part = new Part(); }
}
function look(h: Holder): number { const p = h.part; h.any = null; return p.text.length; }
const rows: Record<string, any> = {};
function read(r: Record<string, any>, key: string): any { return r[key]; }
const holder = new Holder();
rows["a b".split(" ")[0]!] = [1];
holder.any = rows;
holder.replace();
console.log(look(holder), read(rows, "a") === undefined);
"#;
    const WRITER: &str = r#"class Writer {
  [Symbol.dispose](): void { holder.part = new Part(); delete rows["a"]; }
}
holder.any = new Writer();
"#;
    let (plain, writes) = (vir(SRC), vir(&format!("{SRC}{WRITER}")));
    for name in ["_V4look", "Symbol_28recordGet_29_T50string_2c_20dyn"] {
        assert_eq!(counts(&plain, name), 0, "{name}");
        assert_eq!(counts(&writes, name), 1, "{name}");
    }
}
