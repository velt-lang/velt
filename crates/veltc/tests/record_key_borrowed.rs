//! A keyed read, write or `in` of a record in a program whose proxies' traps throw borrows the record
//! and the key: std's hook (std/lang/hooks/proxy_record.velt) holds them itself where a trap runs.
//! Each such access took the record and dropped it again, which was the larger part of what the one
//! error type cost a page of components (#7066).

mod no_window;
mod test_dir;

const SRC: &str = r#"
type R = Record<string, any>;
function read(r: R, k: string | symbol): any { return r[k]; }
function has(r: R, k: string | symbol): boolean { return k in r; }
function write(r: R, k: string | symbol, n: number): void { r[k] = n; }
const p = new Proxy<R>({ a: 1 }, {
  get(t, k) { throw new RangeError("get"); },
  has(t, k) { throw new RangeError("has"); },
  set(t, k, v) { throw new RangeError("set"); },
});
for (const r of [{ a: 2 } as R, p]) {
  try { write(r, "a", 3); console.log(read(r, "a"), has(r, "a")); } catch (e) { console.log((e as Error).message); }
}
"#;

#[test]
fn a_keyed_access_of_a_record_takes_neither_the_record_nor_the_key() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let vir = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut seen = vec![];
    for f in vir.split("\nfn#").skip(1) {
        let head = f.split('(').next().unwrap_or_default();
        let name = head.split(' ').next_back().unwrap_or_default();
        if !["_V4read", "_V3has", "_V5write"].contains(&name) {
            continue;
        }
        let body = f.split("\n}").next().unwrap_or_default();
        assert!(body.contains("KeyProxy"), "`{name}` calls no hook:\n{body}");
        assert!(
            !body.contains("_Gshare_"),
            "`{name}` takes the key:\n{body}"
        );
        // (A write holds the record it changes for the call, once.)
        let takes = body.matches(", 1_u64\n").count();
        let most = usize::from(name == "_V5write");
        assert!(
            takes <= most,
            "`{name}` takes the record {takes} times:\n{body}"
        );
        seen.push(name);
    }
    assert_eq!(seen.len(), 3, "{seen:?}");
}
