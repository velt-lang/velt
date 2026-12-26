//! The heap blocks one `await catchPanic(…)` takes (std/task/panic.velt), counted over many: what it
//! polls the body's promise with (std/task/catch_sched.velt `inline`) is a leaf inside that promise's
//! node, awaited without a block of its own, whatever else the program's promises reject with (#7066).

mod no_window;
mod rc_stats;
mod test_dir;

const SRC: &str = r#"import { catchPanic } from "velt/task";
let n = 0;
async function handler(i: number): Promise<void> { n += i; }
async function sleepy(i: number): Promise<void> { await null; n += i; }
async function fails(i: number): Promise<void> { if (i >= 0) throw new Error("no"); }
async function small(i: number): Promise<u8> { if (i > 1e6) throw new Error("no"); return 1; }
async function truth(i: number): Promise<boolean> { if (i > 1e6) throw new Error("no"); return i > 2; }
const mode = process.argv[2];
const rounds = Number(process.argv[3]);
for (let i = 0; i < rounds; i++) {
  if (mode === "plain") await catchPanic(() => handler(i));
  if (mode === "catch") await catchPanic(() => handler(i)).catch((e) => { n--; });
  if (mode === "sleepy") await catchPanic(() => sleepy(i)).catch((e) => { n--; });
  if (mode === "fails") await catchPanic(() => fails(i)).catch((e) => { n--; });
  if (mode === "first") await catchPanic(() => handler(i), () => { n++; });
}
console.log(await truth(rounds) && await small(rounds) == 1);
"#;

/// The blocks and strings the program makes in `rounds` rounds of `mode`.
fn made(exe: &std::path::Path, mode: &str, rounds: u32) -> u64 {
    let out = no_window::command(exe)
        .args([mode, &rounds.to_string()])
        .env("VELT_RC_STATS", "1")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{mode}: {err}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "true\n", "{mode}");
    let (made, freed) = rc_stats::balance(&err).expect("the counts of blocks");
    assert_eq!(made, freed, "{mode}: {err}");
    made
}

#[test]
fn catch_panic_takes_no_block_for_its_own_wait() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    let exe = dir
        .path()
        .join(format!("main{}", std::env::consts::EXE_SUFFIX));
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o"])
        .arg(&exe)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    for (mode, blocks) in [
        ("plain", 2),
        ("catch", 4),
        ("sleepy", 4),
        ("fails", 5),
        ("first", 2),
    ] {
        let each = (made(&exe, mode, 300) - made(&exe, mode, 100)) / 200;
        assert_eq!(each, blocks, "{mode}");
    }
}
