//! Turns for the tests that make units of std, which take much memory.

/// How many of the tests that make units of std work at once on the machine, whatever files and
/// processes they are in: making one takes about 900 MB beside the builds, and CI runs eight copies of
/// a changed file together.
const AT_ONCE: usize = 2;

/// Waits for one of the turns; it ends with the file.
pub fn turn() -> std::fs::File {
    // Not the system's temporary directory: each copy that `cargo xtask repeat` runs has its own.
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(dir).unwrap();
    let of = |i: usize| {
        let path = dir.join(format!("velt-unit-turn-{i}.lock"));
        std::fs::File::create(path).unwrap()
    };
    loop {
        for file in (0..AT_ONCE).map(of) {
            if file.try_lock().is_ok() {
                return file;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}
