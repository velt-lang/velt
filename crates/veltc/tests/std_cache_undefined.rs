//! `undefined` as an `any` is one immortal box (velt_vir `Cx::undefined_box`, #4285), which
//! the drop glue of its table never frees. Std code served from the std cache makes `undefined`
//! too (the `any` array methods: `pop`, `shift`, `find`, `at`, the `sort` comparator), and must
//! point it at the program's box, not at a copy in its own object, which the program's drop glue
//! would take for a heap box and free. The box has identity, so the cached objects import it
//! (veltc `std_cache::statics::has_identity`). With the cache filled as `velt cache warm` fills
//! it, a debug build links those objects and prints what the golden prints.

use std::path::Path;

mod no_window;
mod runtime_support;
mod test_dir;

#[test]
fn std_code_from_the_cache_makes_the_programs_undefined() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    runtime_support::build_native_runtime(&repo);
    let golden = repo.join("tests/golden/lang/any_array_methods");
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let cache = dir.join("cache");
    let src = std::fs::read_to_string(golden.with_extension("velt")).unwrap();
    std::fs::write(dir.join("a.velt"), src).unwrap();
    let build = |out: &str, fill: bool| {
        let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["build", "a.velt", "-o", out])
            .current_dir(dir)
            .env("VELT_STD_OBJECT_STATS", "1")
            .env("VELT_BUILD_CACHE", &cache)
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_PREBUILT_HOOKS", "0")
            .env_remove("VELT_STD_OBJECT")
            .env_remove("VELT_RT_LINK");
        if fill {
            cmd.env("VELT_STD_OBJECT_FILL", "1");
        }
        let o = cmd.output().unwrap();
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{err}");
        err
    };
    build("fill", true);
    let warm = build("warm", false);
    assert!(warm.contains("found,"), "no std objects linked:\n{warm}");
    let exe = dir
        .join("warm")
        .with_extension(std::env::consts::EXE_EXTENSION);
    let o = crate::no_window::command(&exe).output().unwrap();
    let want = std::fs::read_to_string(golden.with_extension("out")).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        want,
        "exit {:?}: {}",
        o.status.code(),
        String::from_utf8_lossy(&o.stderr)
    );
}
