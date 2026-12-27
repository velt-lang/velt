//! Save → first response, measured (ignored; run it by its name).

use super::*;

/// How the benchmark edits `hello_server` for edit number `n`.
#[derive(Clone, Copy, Debug)]
enum BenchEdit {
    /// The response text only: a hot swap in JIT mode.
    Body,
    /// The response text and `main` (a restart in JIT mode too).
    BodyAndMain,
}

/// Save → first response from the new version (median of 10 edits of hello_server): JIT hot
/// swap, JIT restart, and `--exe` restart.
#[test]
#[ignore]
fn bench_save_to_first_response() {
    let runs = [
        (Mode::Jit, BenchEdit::Body),
        (Mode::Jit, BenchEdit::BodyAndMain),
        (Mode::Exe, BenchEdit::Body),
    ];
    for (mode, edit) in runs {
        let times = bench(mode, edit);
        println!(
            "save → first response, {mode:?} {edit:?}: median {:.1} ms, min {:.1} ms, max {:.1} ms",
            times[times.len() / 2].as_secs_f64() * 1e3,
            times[0].as_secs_f64() * 1e3,
            times[times.len() - 1].as_secs_f64() * 1e3
        );
    }
}

/// Sorted save → first response times of 10 edits.
fn bench(mode: Mode, edit: BenchEdit) -> Vec<Duration> {
    let case = root().join("tests/reload/hello_server/1");
    let dir = TestDir::new();
    apply(&case, dir.path());
    let source = std::fs::read_to_string(dir.path().join("main.velt")).unwrap();
    let dev = Dev::start(dir.path(), mode.flags());
    dev.wait_stderr(Mark::default(), "velt dev: started")
        .unwrap();
    let port = dev.port().unwrap();
    let mut times = vec![];
    for n in 2..12 {
        std::thread::sleep(Duration::from_millis(100));
        let body = format!("v{n}");
        let mut text = source.replace("\"v1\"", &format!("\"{body}\""));
        if let BenchEdit::BodyAndMain = edit {
            text = text.replace("sleep(1000000000)", &format!("sleep(100000000{n})"));
        }
        let saved = Instant::now();
        save(&dir.path().join("main.velt"), text);
        while get(port, "/").ok().as_deref() != Some(body.as_str()) {
            std::thread::sleep(Duration::from_millis(1));
        }
        times.push(saved.elapsed());
    }
    times.sort();
    times
}
