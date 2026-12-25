//! A class called without `new` through an `any` throws a `TypeError` whose message is made when the
//! program runs (velt_vir's lower/any_not_fn.rs `class_call_check`): each one a `catch` takes gives its
//! message back (#6688).

mod no_window;
mod rc_stats;
mod test_dir;

const SRC: &str = r#"class K { id = 1; }
const f: any = K;
const p: any = new Proxy(f, {});
const o: any = { make: f };
let n = 0;
function plain(g: any): string {
  try { return String(g(1)); } catch (e) { return (e as Error).message; }
}
function through(s: string): string {
  try {
    try { o.make(s, [1, 2]); } finally { n += 1; }
  } catch (e) { return s + (e instanceof TypeError); }
  return s;
}
function unread(): number {
  try { f(2); } catch { return 1; }
  return 0;
}
async function awaited(): Promise<string> {
  try { await f(1); } catch (e) { return (e as Error).message; }
  return "";
}
for (let i = 0; i < 20; i++) {
  plain(f);
  plain(p);
  through("t" + i);
  n += unread();
  await awaited();
}
console.log(n, plain(f), through("x"));
"#;

#[test]
fn a_caught_call_of_a_class_gives_its_message_back() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    for args in [
        &["run", "main.velt"][..],
        &["run", "--release", "main.velt"],
    ] {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(args)
            .env("VELT_RC_STATS", "1")
            .env("VELT_DEBUG_ALLOC", "1")
            .current_dir(dir.path())
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {err}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "40 Class constructor K cannot be invoked without 'new' xtrue\n"
        );
        assert!(!err.contains("debug-alloc"), "{args:?}: {err}");
        let (made, freed) = rc_stats::balance(&err).expect("the counts of blocks");
        assert_eq!(made, freed, "{args:?}: {err}");
    }
}
