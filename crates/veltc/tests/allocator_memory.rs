//! The allocator commits memory as it is used (std's `heapStart`, heap_mimalloc.velt `blockStart`). Committed eagerly, as
//! mimalloc does by default where memory is overcommitted (Linux), an arena is marked for
//! transparent huge pages and each worker's first allocations made 2 MiB resident: a server
//! allocating on every worker used several times the memory its data needed.

#![cfg(target_os = "linux")]

mod no_window;
mod test_dir;

/// A program allocating a little on each worker, then printing its resident set size.
const PROGRAM: &str = "import { workerCount } from \"velt/task\";

async function fill(i: i64): Promise<i64> {
  const kept: i64[][] = [];
  for (let k = 0; k < 2000; k++) {
    kept.push([i, k]);
  }
  return kept.length as i64;
}

async function main() {
  const tasks: Promise<i64>[] = [];
  // Read once: the count can grow by spare workers while tasks run.
  const workers = workerCount();
  for (let i = 0; i < workers; i++) {
    tasks.push(spawn(fill(i), { worker: i }));
  }
  let n: i64 = 0;
  for (const t of tasks) {
    n += await t;
  }
  console.log(n, workers, process.memoryUsage().rss);
}
";

/// The resident set size the program reports on `threads` workers, with `env` set.
fn rss(dir: &std::path::Path, threads: u32, env: &[(&str, &str)]) -> u64 {
    let mut cmd = crate::no_window::command(dir.join("main"));
    cmd.env("VELT_THREADS", threads.to_string());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    let mut words = text.split_whitespace();
    let n: u64 = words.next().and_then(|w| w.parse().ok()).expect("count");
    let workers: u64 = words.next().and_then(|w| w.parse().ok()).expect("workers");
    assert_eq!(n, workers * 2000, "{text}");
    assert!(workers >= u64::from(threads), "{text}");
    words.next().and_then(|w| w.parse().ok()).expect("rss")
}

#[test]
fn workers_allocating_a_little_keep_the_process_small() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o", "main"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lazy = rss(dir.path(), 8, &[]);
    // Huge pages only where the kernel hands them out on request.
    let thp = std::fs::read_to_string("/sys/kernel/mm/transparent_hugepage/enabled")
        .is_ok_and(|s| s.contains("[madvise]") || s.contains("[always]"));
    if thp {
        // What 7 more workers add, so the process's fixed part (the runtime, the binary, the
        // main thread) doesn't count: committed eagerly each worker's first allocations make
        // 2 MiB resident, as they use it a few KiB. Comparing whole processes failed when the
        // fixed part grew to half of the eager total.
        let grown =
            |env: &[(&str, &str)]| rss(dir.path(), 8, env).saturating_sub(rss(dir.path(), 1, env));
        let (lazy_grown, eager_grown) =
            (grown(&[]), grown(&[("MIMALLOC_ARENA_EAGER_COMMIT", "1")]));
        assert!(
            lazy_grown * 2 < eager_grown,
            "7 more workers committing as used: {lazy_grown} more bytes resident; eagerly: {eager_grown}"
        );
    }
    assert!(lazy < 24 << 20, "{lazy} bytes resident");
}

/// A program printing mimalloc's arena reserve (KiB) as its start left it.
const ARENA_RESERVE_PROGRAM: &str = "declare c(\"c\") function mi_option_get(option: i32): i64;

function main() {
  // SAFETY: reads an option (`mi_option_arena_reserve`); no other effect.
  console.log(unsafe { mi_option_get(23) });
}
";

/// The first arena reserves 64 MiB, not mimalloc's 1 GiB: an idle server kept about 150 KiB more
/// of the arena's bookkeeping resident. `MIMALLOC_ARENA_RESERVE` still overrides it.
#[test]
fn the_first_arena_reserves_64_mib_unless_the_environment_says_otherwise() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), ARENA_RESERVE_PROGRAM).unwrap();
    // mimalloc is in the runtime's archive; its header isn't the C library's: unchecked.
    std::fs::write(
        dir.path().join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"arena\", version: \"0.1.0\", native: { c: { c: { unchecked: true } } } };\n",
    )
    .unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o", "main"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let reserve = |env: &[(&str, &str)]| {
        let mut cmd = crate::no_window::command(dir.path().join("main"));
        for (k, v) in env {
            cmd.env(k, v);
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    assert_eq!(reserve(&[]), "65536");
    assert_eq!(reserve(&[("MIMALLOC_ARENA_RESERVE", "1GiB")]), "1048576");
}
