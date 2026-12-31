//! That `velt dev` calls an object of std in its library of lasting modules.

use std::path::Path;

use super::reload_support::{Dev, Mark};

/// `velt dev` of the program in `dir`, which prints `want`, twice: the first start links the library with
/// `found`'s object, the second calls it.
pub fn dev_takes_it(dir: &Path, found: impl Fn(&str) -> bool, want: &str) {
    let cache = dir.join("cache").to_string_lossy().into_owned();
    let env = [
        ("VELT_BUILD_CACHE", cache.as_str()),
        ("VELT_STD_OBJECT_STATS", "1"),
    ];
    for there in [false, true] {
        let dev = Dev::start_with_env(dir, &["-v"], &env);
        let says = |line: &str| {
            let said = dev.wait_stderr(Mark::default(), line);
            said.unwrap_or_else(|e| panic!("{e}"));
        };
        says("program exited with code 0");
        if !there {
            says("the library of std's lasting modules is linked and open");
        }
        let out = dev.stdout_since(Mark::default());
        assert_eq!(
            out,
            want.lines().collect::<Vec<_>>(),
            "{}",
            dev.transcript()
        );
        let said = dev.stderr_since(Mark::default());
        let is_found = said.iter().any(|l| found(l) && l.contains("object found"));
        assert_eq!(is_found, there, "{}", dev.transcript());
    }
}
