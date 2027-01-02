//! The LLVM release backend split into codegen units: the goldens run every program in one unit
//! wherever clang is installed (`--release` picks LLVM then, crates/veltc/src/backend.rs), so
//! this runs the programs that depend on what units share (`VELT_CODEGEN_UNITS`), against their
//! `.out` and `.code`. Skipped with a note when clang is unavailable. `velt build --emit llvm`
//! must print IR without needing clang.

use std::path::{Path, PathBuf};

mod no_window;
mod work_dir;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

/// Goldens that depend on symbols shared between codegen units, forced into three units: a
/// static's address compared across units (the JSON writer's vtable checks), interface and
/// override dispatch through vtables, escaping closures with shared captured variables, a
/// recursive class tree freed through recursive drop glue (kept in one unit), and a mark that is
/// an address (an error made without a message). Each
/// build must have written one object per unit (`VELT_CODEGEN_UNITS` is capped at the core count).
#[test]
fn goldens_split_into_codegen_units() {
    if !velt_codegen_llvm::available() {
        eprintln!("note: clang not available; skipping the codegen-unit goldens");
        return;
    }
    let root = root();
    let work = work_dir::work_dir(&root, "golden-work-llvm-units");
    std::fs::create_dir_all(&work).expect("work dir");
    let failures: Vec<String> = [
        "lang/json_dynamic_generic",
        "lang/errors_dispatch",
        "lang/share_closure_cells",
        "lang/narrow_nullable_field",
        "lang/error_message_getter",
        "lang/error_message_getter_inspect",
    ]
    .iter()
    .map(|name| root.join("tests/golden").join(format!("{name}.velt")))
    .filter_map(|f| {
        let unit = |i: usize| {
            let stem = f.file_stem().expect("stem").to_string_lossy();
            let ext = if cfg!(windows) { "obj" } else { "o" };
            // `velt run` of a file of another directory builds in a directory of its own.
            let name = format!("{stem}.cgu{i}.{ext}");
            let dirs = std::fs::read_dir(work.join("target/velt"));
            let found = (dirs.into_iter().flatten().flatten())
                .map(|d| d.path().join(&name))
                .find(|p| p.exists());
            found.unwrap_or_else(|| work.join("target/velt").join(&name))
        };
        let units = std::thread::available_parallelism().map_or(1, |n| n.get().min(3));
        for i in 1..=3 {
            let _ = std::fs::remove_file(unit(i));
        }
        run_golden(&f, &work, 3).or_else(|| {
            let written = (1..=3).filter(|&i| unit(i).exists()).count() + 1;
            (written != units)
                .then(|| format!("{}: {written} unit object(s), want {units}", f.display()))
        })
    })
    .collect();
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
}

/// The LLVM backend's inline helpers, against Node's output: `%` on `f64` (its whole-number fast
/// path and `fmod` fallback), the int32 operators (`@velt.to_int32`, `mul_int32`, `add_int32`,
/// `clz32`) and the string helpers (`@velt.str_drop`, `str_eq`, `str_cmp_byte`, `str_hash`: keys
/// hashed inline and by the runtime must agree), with `charCodeAt` and the `Map` probes
/// `velt_opt` merges alongside, and the f16/bf16 square root (`@velt.sqrt_f32` and the
/// narrowing helpers), the vector sums (`sumWide()`: `psadbw` and `pmaddwd` on x86), and integers
/// compared with whole doubles (`numrep`'s `int_compare`, with `bitand`/`bitor` on `bool`). Each
/// helper is defined in every codegen unit that uses it, so each golden runs split into two units
/// (the goldens run them in one).
#[test]
fn inline_helpers_with_llvm() {
    if !velt_codegen_llvm::available() {
        eprintln!("note: clang not available; skipping the inline-helper goldens");
        return;
    }
    let root = root();
    let work = work_dir::work_dir(&root, "golden-work-llvm-helpers");
    std::fs::create_dir_all(&work).expect("work dir");
    let failures: Vec<String> = [
        "lang/float_remainder",
        "lang/numbers_int32_ops",
        "lang/number_globals",
        "lang/string_fast_paths",
        "lang/string_compare_literals",
        "lang/char_code_at",
        "lang/map_string_keys",
        "lang/map_probe_reuse",
        "lang/f16_sqrt",
        "std/simd_sum",
        "lang/int_compare_bounds",
    ]
    .iter()
    .map(|name| root.join("tests/golden").join(format!("{name}.velt")))
    .filter_map(|f| run_golden(&f, &work, 2))
    .collect();
    assert!(
        failures.is_empty(),
        "
{}",
        failures.join(
            "

"
        )
    );
}

/// A small program with tasks has the executor in two codegen units and all else in one
/// (velt_codegen_llvm/src/units/mod.rs `EXECUTOR_APART`): the executor is std code, about 35 000
/// statements, on which with the rest one clang took 5 s. What is one unit runs as before.
/// bench/async/await_chain.velt is well under the 80 000 statements from which programs are split
/// by content. If std grows this program past that bound, look at what grew before the bound.
#[test]
fn the_executor_of_a_small_program_has_codegen_units_of_its_own() {
    if !velt_codegen_llvm::available() {
        eprintln!("note: clang not available; skipping the unit count check");
        return;
    }
    let root = root();
    let work = work_dir::work_dir(&root, "golden-work-llvm-executor-units");
    std::fs::create_dir_all(&work).expect("work dir");
    let exe = work.join(format!(
        "await_chain{}",
        if cfg!(windows) { ".exe" } else { "" }
    ));
    // The objects of the units after the first, beside the executable (`<exe>.cgu<N>.o`).
    let more_units = || -> Vec<String> {
        std::fs::read_dir(&work)
            .expect("work dir")
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.starts_with("await_chain") && n.contains(".cgu"))
            .collect()
    };
    for name in more_units() {
        let _ = std::fs::remove_file(work.join(name));
    }
    let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "--backend", "llvm"])
        .arg(root.join("bench/async/await_chain.velt"))
        .arg("-o")
        .arg(&exe)
        .current_dir(&work)
        .env_remove("VELT_CODEGEN_UNITS")
        .env("VELT_BUILD_CACHE", "off")
        .output()
        .expect("run velt");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let more = more_units();
    let program = root.join("bench/async/await_chain.velt");
    let weight = vir_weight(&program, &work);
    assert!(
        more.len() == 2 && weight < 80_000,
        "bench/async/await_chain.velt has the unit objects {more:?} beside the first \
         (its weight: {weight} statements; the bounds are velt_codegen_llvm's ONE_UNIT_BELOW and \
         EXECUTOR_APART)"
    );
}

/// The planner's weight of program `f` (velt_codegen_llvm/src/units/mod.rs `weight`: each
/// function's statements and terminators), read from its release VIR (`--emit vir`), where each
/// statement and terminator is a line indented by four spaces inside a function's body.
fn vir_weight(f: &Path, work: &Path) -> usize {
    let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "--emit", "vir"])
        .arg(f)
        .current_dir(work)
        .env("VELT_BUILD_CACHE", "off")
        .output()
        .expect("run velt");
    let vir = String::from_utf8_lossy(&o.stdout);
    let mut in_fn = false;
    let mut weight = 0;
    for line in vir.lines() {
        if line.starts_with("fn#") {
            in_fn = true;
        } else if line.starts_with('}') {
            in_fn = false;
        } else if in_fn && line.starts_with("    ") {
            weight += 1;
        }
    }
    weight
}

/// Runs one golden in a release build through LLVM with `units` codegen units; returns the
/// mismatch report, if any.
fn run_golden(f: &Path, work: &Path, units: usize) -> Option<String> {
    let want = std::fs::read_to_string(f.with_extension("out"))
        .expect(".out")
        .replace("\r\n", "\n");
    let want_code: i32 = std::fs::read_to_string(f.with_extension("code"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["run", "--release", "--backend", "llvm"])
        .arg(f)
        .current_dir(work)
        .env("VELT_CODEGEN_UNITS", units.to_string());
    let o = cmd.output().expect("run velt");
    let got = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
    let code = o.status.code().unwrap_or(-1);
    (got != want || code != want_code).then(|| {
        format!(
            "{}: exit {code} (want {want_code})\n--- want ---\n{want}--- got ---\n{got}--- stderr ---\n{}",
            f.display(),
            String::from_utf8_lossy(&o.stderr)
        )
    })
}

#[test]
fn emit_llvm_prints_ir() {
    let root = root();
    let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--emit", "llvm"])
        .arg(root.join("tests/golden/m1/functions.velt"))
        .output()
        .expect("run velt");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let ir = String::from_utf8_lossy(&o.stdout);
    assert!(ir.contains("target triple = "), "{ir}");
    assert!(ir.contains("define dso_local i32 @\"velt_main\"()"), "{ir}");
}
