//! What a conversion of an `any` to an object type costs (std extra_keys.velt): the object keeps its
//! source for the keys its type lacks, in one object with the lists of the keys written, their
//! values and the keys deleted. The order of a spread's keys has a list only where a spread makes
//! the object, and a symbol key is asked for (`in`, a method called through `any`, for every type of
//! the program) only in a program that has one.

mod no_window;
mod test_dir;

const SRC: &str =
    "function count(o: { items: { length: number } }): number { return o.items.length; }
const v: any = { items: [1, 2] };
let t = 0;
for (let i = 0; i < 20; i++) { t += count(v); }
console.log(t);
console.log(v.items.length);
";

#[test]
fn a_conversion_makes_only_the_lists_it_needs() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let v = String::from_utf8_lossy(&out.stdout);
    let from: Vec<&str> = (v.lines())
        .skip_while(|l| {
            !(l.starts_with("fn#") && l.contains("extra__keysN9ExtraKeysM11constructor("))
        })
        .take_while(|l| *l != "}")
        .collect();
    // Its lists (the keys, their values, those gone) lie in the object, empty: `string[]` and `any[]`
    // are not counted in this program, and the one for a spread's order is `null`.
    let empty = from
        .iter()
        .filter(|l| l.contains("{ 0_ptr, 0_u64, 0_u64 }"))
        .count();
    assert!(empty >= 3, "the constructor's lists: {}", from.join("\n"));
    let allocs = from.iter().filter(|l| l.contains("heapAlloc(")).count();
    assert_eq!(allocs, 0, "{}", from.join("\n"));
    let has = |l: &&str| l.starts_with("fn#") && l.contains(" _Ganyhas_");
    let tables: Vec<&str> = v.lines().filter(has).collect();
    assert!(tables.is_empty(), "`in` for types nothing asks: {tables:?}");
}
