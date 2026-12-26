//! A narrowed field read (`this.entries.size` after `this.entries != null`) of a type a program
//! can proxy: the read checks the field again and stops at a nothing (`check_narrowed_field`),
//! so what it reads is a value. It also made a view of `null` for a nothing there, owned by a
//! slot dropped after the read: a drop call per read on a path that never runs. std's `Record`
//! reads its map (field 0, `Map<K, V> | null`) that way, so in sigx, which proxies maps, a key
//! set made four such drop calls, and the JSX render ran 4.5% more instructions.
//!
//! The check: in the VIR of `[RECORD_SET]` and of the `for...in` walk's start, step and key, at
//! most one drop of a map (or an optional map) of the record's key and value types.

mod no_window;
mod test_dir;

const SRC: &str = "function wrap(t: Map<string, any>): Map<string, any> {
  return new Proxy(t, {});
}
const m = wrap(new Map<string, any>());
m.set(\"a\", 1);
const r: Record<string, any> = {};
for (let i = 0; i < 3; i++) {
  r[`k${i}`] = i;
}
let keys = \"\";
for (const k in r) {
  keys += k;
}
console.log(keys, m.size);
";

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

/// The calls of a drop of `Map<string, any>` or `Map<string, any> | null` in the function whose
/// name contains `name` (exactly one such function).
fn map_drops(vir: &str, name: &str) -> usize {
    let starts: Vec<usize> = vir
        .lines()
        .enumerate()
        .filter(|(_, l)| l.starts_with("fn#") && l.contains(name))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(starts.len(), 1, "functions named like {name}: {starts:?}");
    vir.lines()
        .skip(starts[0] + 1)
        .take_while(|l| !l.starts_with("fn#"))
        .filter(|l| {
            l.contains("call ")
                && (l.contains("_Gdrop_84std_2fprelude_2fmap_3a_3aMap_3cstring_2c_20dyn")
                    || l.contains(
                        "_Gdrop_96Option_3cstd_2fprelude_2fmap_3a_3aMap_3cstring_2c_20dyn",
                    ))
        })
        .count()
}

/// [`SRC`] with a record two owners hold: records are counted too, as in sigx.
fn counted_src() -> String {
    format!("{SRC}const same = r;\nsame.k3 = 3;\nconsole.log(Object.keys(r).length, same === r);\n")
}

#[test]
fn a_record_reads_a_proxiable_map_once_per_write_and_walk_start() {
    at_most_one_drop(SRC);
}

/// Where records are counted, a read of the map is one through a counted object, and the test
/// `this.entries != null` took a share of it for its arms: a count change and a drop call more
/// per test, though no arm reads what was tested.
#[test]
fn a_counted_record_tests_its_map_without_a_share() {
    at_most_one_drop(&counted_src());
}

fn at_most_one_drop(src: &str) {
    let v = vir(src);
    for name in [
        "Symbol_28recordSet_29_T",
        "Symbol_28recordKeyWalk_29_T",
        "Symbol_28recordKeyStep_29_T",
        "Symbol_28recordKeyAt_29_T",
    ] {
        let n = map_drops(&v, name);
        assert!(
            n <= 1,
            "{name}: {n} drops of the record's map (want at most 1)"
        );
    }
}
