//! `--cpu` (#1613, https://veltlang.com/docs/tooling/platforms/ "CPU"): which setting wins (`--cpu`, `$VELT_CPU`,
//! the package's `build.cpu`), what std's start-up check checks for it (the build's
//! `velt_simd_cpu_required()`, seen in the printed VIR on any host), and its message on an x86_64
//! host, where `$VELT_CPU_DISABLE` takes a feature away.

use std::path::Path;
use std::process::Output;

mod no_window;
mod test_dir;

const VELT: &str = env!("CARGO_BIN_EXE_velt");
const PROGRAM: &str = "function main() {\n  console.log(\"started\");\n}\n";

fn velt(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = no_window::command(VELT);
    cmd.args(args).current_dir(dir).env_remove("VELT_CPU");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

/// What std's start-up check (std/lang/cpu/start.velt `checkCpu`) checks the CPU for in the VIR
/// `velt build <args>` prints for x86_64 Linux: the feature word bits the driver puts in place of
/// `velt_simd_cpu_required()` (`driver/cpu_check.rs`), 0 for none.
fn required(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> u64 {
    let mut all = vec![
        "build",
        "--target",
        "x86_64-unknown-linux-gnu",
        "--emit",
        "vir",
    ];
    all.extend(args);
    let o = velt(dir, &all, env);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    required_in(&String::from_utf8(o.stdout).unwrap())
}

/// [`required`] of printed VIR: in the definition of `checkCpu`, the constant the call's result
/// was, which a `goto` follows.
fn required_in(vir: &str) -> u64 {
    let from = vir
        .find("N8checkCpu() -> unit baseline {")
        .expect("std's start-up check");
    let body: Vec<&str> = vir[from..].lines().take_while(|l| *l != "}").collect();
    assert!(!body.iter().any(|l| l.contains("velt_simd_cpu_required")));
    body.windows(2)
        .find_map(|w| {
            let value = w[0].trim().split(" = ").nth(1)?.strip_suffix("_u64")?;
            w[1].trim()
                .starts_with("goto")
                .then(|| value.parse().ok())?
        })
        .expect("the requirement")
}

fn checks_the_cpu(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> bool {
    required(dir, args, env) != 0
}

/// Where the start-up check's code may come from: the check (std/lang/cpu, std/lang/hooks/cpu),
/// its work (cpu_found), the process's exit call (`#exit`) and velt/ffi's pointers.
const START_UP_MODULES: &[&str] = &[
    "std/lang/cpu/",
    "std/lang/hooks/cpu::",
    "std/lang/hooks/cpu_found::",
    "std/lang/hooks/exit_c::",
    "std/lang/hooks/exit_win32::",
    "std/ffi/ptr",
];

/// The start-up check and what it reaches are compiled for the baseline CPU (`velt_vir`
/// `start_up`), so that a CPU without the build's features gets the error, not an illegal
/// instruction. That must be the check's own code: std's writer and string core are prebuilt
/// objects a build links compiled for `--cpu` (out_native's and str_core's, with BMI2 and AVX
/// code for `--cpu x86-64-v3`), so the check's error never goes through them. In hello world's
/// VIR, every function marked `baseline` comes from [`START_UP_MODULES`], on every native target.
#[test]
fn the_start_up_check_reaches_only_its_own_code() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
    for target in [
        "x86_64-unknown-linux-gnu",
        "aarch64-apple-darwin",
        "x86_64-pc-windows-msvc",
    ] {
        let args = ["build", "main.velt", "--target", target, "--emit", "vir"];
        let o = velt(dir.path(), &args, &[]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let vir = String::from_utf8(o.stdout).unwrap();
        let baseline: Vec<String> = (vir.lines())
            .filter(|l| l.starts_with("fn#") && l.ends_with(" baseline {"))
            .filter_map(|l| l.split_whitespace().nth(2))
            .map(|s| velt_vir::mangle::demangle(s.split('(').next().unwrap_or(s)))
            .collect();
        assert!(
            baseline.iter().any(|f| f.ends_with("::checkCpu")),
            "{target}: {baseline:?}"
        );
        let others: Vec<&String> = (baseline.iter())
            .filter(|f| !START_UP_MODULES.iter().any(|m| f.starts_with(m)))
            .collect();
        assert!(others.is_empty(), "{target}: {others:?}");
    }
}

#[test]
fn the_flag_wins_over_the_environment_and_the_package() {
    let dir = test_dir::TestDir::new();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/main.velt"), PROGRAM).unwrap();
    let manifest = |build: &str| {
        let text = format!(
            "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = \
             {{ name: \"app\", version: \"0.1.0\"{build} }};\n"
        );
        std::fs::write(root.join("package.velt"), text).unwrap();
    };
    manifest("");
    // x86-64-v2 by default.
    assert!(checks_the_cpu(root, &[], &[]));
    assert!(!checks_the_cpu(root, &["--cpu", "baseline"], &[]));
    manifest(", build: { cpu: \"baseline\" }");
    assert!(!checks_the_cpu(root, &[], &[]));
    assert!(checks_the_cpu(root, &[], &[("VELT_CPU", "x86-64-v3")]));
    let flag = checks_the_cpu(root, &["--cpu", "baseline"], &[("VELT_CPU", "x86-64-v3")]);
    assert!(!flag);
    // A single file in the package takes its setting too.
    assert!(!checks_the_cpu(root, &["src/main.velt"], &[]));
    // An x86 CPU does not apply to an arm64 build from the package, and is an error from --cpu.
    manifest(", build: { cpu: \"x86-64-v3\" }");
    let arm = [
        "build",
        "--target",
        "aarch64-unknown-linux-gnu",
        "--emit",
        "obj",
    ];
    assert!(velt(root, &arm, &[]).status.success());
    let o = velt(root, &[&arm[..], &["--cpu", "x86-64-v3"]].concat(), &[]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("is for x86_64 targets"), "{err}");
    let o = velt(root, &["build", "--cpu", "Zen 4"], &[]);
    assert!(String::from_utf8_lossy(&o.stderr).contains("unknown CPU `Zen 4`"));
    // An arm64 CPU from the environment or the package leaves x86_64 code at x86-64-v2, checked.
    assert!(checks_the_cpu(root, &[], &[("VELT_CPU", "neoverse-n1")]));
    manifest(", build: { cpu: \"neoverse-n1\" }");
    assert!(checks_the_cpu(root, &[], &[]));
    // ... and an x86_64 one from either leaves arm64 code alone, without reaching clang.
    for release in [&[][..], &["--release"]] {
        let env = [("VELT_CPU", "znver5")];
        let o = velt(root, &[&arm[..], release].concat(), &env);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
}

/// A CPU name no architecture has is the same error in debug and release builds, with the name
/// it is closest to; one of the other architecture's names from `--cpu` says which it is for.
#[test]
fn cpu_names_are_checked_against_the_target() {
    let dir = test_dir::TestDir::new();
    let root = dir.path();
    std::fs::write(root.join("main.velt"), PROGRAM).unwrap();
    let x86 = [
        "build",
        "--target",
        "x86_64-unknown-linux-gnu",
        "--emit",
        "obj",
    ];
    for release in [&[][..], &["--release"]] {
        let o = velt(
            root,
            &[&x86[..], release, &["--cpu", "skylkae", "main.velt"]].concat(),
            &[],
        );
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(!o.status.success(), "{err}");
        assert!(err.contains("unknown CPU `skylkae`"), "{err}");
        assert!(err.contains("did you mean `skylake`?"), "{err}");
        assert!(!err.contains("compiler bug"), "{err}");
        let o = velt(
            root,
            &[&x86[..], release, &["--cpu", "neoverse-n1", "main.velt"]].concat(),
            &[],
        );
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(
            err.contains("`--cpu neoverse-n1` is for aarch64 targets"),
            "{err}"
        );
    }
    let o = velt(root, &["build", "--cpu", "main.velt"], &[]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("not the file `main.velt`"), "{err}");
}

/// `--emit llvm` prints the IR clang compiles for the CPU (rounding without SSE4.1 for the
/// baseline), and a release build checks for a CPU name the features clang gives it.
#[test]
fn printed_ir_is_for_the_cpu() {
    let dir = test_dir::TestDir::new();
    let root = dir.path();
    let floor = "function main() {\n  const x = Number(process.argv.length) / 3;\n  \
                 console.log(Math.floor(x));\n}\n";
    std::fs::write(root.join("main.velt"), floor).unwrap();
    let ir = |cpu: &[&str]| {
        let args = [
            "build",
            "--target",
            "x86_64-unknown-linux-gnu",
            "--emit",
            "llvm",
        ];
        let o = velt(root, &[&args[..], cpu, &["main.velt"]].concat(), &[]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    };
    let default = ir(&[]);
    assert_eq!(required(root, &["main.velt"], &[]), 63, "x86-64-v2");
    assert!(default.contains("@llvm.floor.f64"));
    let baseline = ir(&["--cpu", "baseline"]);
    assert_eq!(required(root, &["--cpu", "baseline", "main.velt"], &[]), 0);
    assert!(
        !baseline.contains("@llvm.floor.f64"),
        "no roundsd without SSE4.1"
    );
    if velt_codegen_llvm::available() {
        // Cranelift's `alderlake` has no AVX2; clang's has, and the check checks it.
        // The LLVM backend without the optimizer, so the check stays a function of its own.
        let llvm = ["--backend", "llvm", "--cpu", "alderlake", "main.velt"];
        let mask = required(root, &llvm, &[]);
        const AVX2: u64 = 1 << 7;
        assert_ne!(mask & AVX2, 0, "{mask:#x}");
    }
}

/// The executable is rebuilt when only the CPU changes (#1613): built for x86-64-v2, then for
/// the baseline into the same file, it runs on a CPU without POPCNT.
#[test]
fn another_cpu_relinks_the_program() {
    if !cfg!(target_arch = "x86_64") {
        return;
    }
    let dir = test_dir::TestDir::new();
    let root = dir.path();
    std::fs::write(root.join("main.velt"), PROGRAM).unwrap();
    let exe = root.join(if cfg!(windows) { "app.exe" } else { "app" });
    let build = |cpu: &str| {
        let args = [
            "build",
            "main.velt",
            "--cpu",
            cpu,
            "-o",
            exe.to_str().unwrap(),
        ];
        let o = velt(root, &args, &[]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        std::fs::read(&exe).unwrap()
    };
    let run = || {
        no_window::command(exe.to_str().unwrap())
            .env("VELT_CPU_DISABLE", "popcnt")
            .output()
            .unwrap()
    };
    let v2 = build("x86-64-v2");
    assert_eq!(run().status.code(), Some(1));
    let baseline = build("baseline");
    assert_ne!(v2, baseline);
    let o = run();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "started\n");
}

/// On an x86_64 host: a program built for x86-64-v2 on a CPU without POPCNT (as
/// `$VELT_CPU_DISABLE` makes it look) says so and exits with 1 before `main`; built for the
/// baseline it runs.
#[test]
fn a_cpu_without_a_feature_gets_a_message_not_a_crash() {
    if !cfg!(target_arch = "x86_64") {
        return;
    }
    let dir = test_dir::TestDir::new();
    let root = dir.path();
    std::fs::write(root.join("main.velt"), PROGRAM).unwrap();
    let no_popcnt = [("VELT_CPU_DISABLE", "popcnt")];
    for cpu in ["x86-64-v2", "native"] {
        let o = velt(root, &["run", "--cpu", cpu, "main.velt"], &no_popcnt);
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(1), "{cpu}: {err}");
        assert!(o.stdout.is_empty(), "{cpu}: main ran");
        assert!(err.contains("this CPU lacks POPCNT"), "{cpu}: {err}");
        assert!(err.contains("`--cpu baseline`"), "{cpu}: {err}");
    }
    let o = velt(root, &["run", "--cpu", "x86-64-v2", "main.velt"], &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = velt(root, &["run", "--cpu", "baseline", "main.velt"], &no_popcnt);
    assert_eq!(String::from_utf8_lossy(&o.stdout), "started\n");
}

/// The arguments that build a program for each path `f16x8`'s arithmetic has on this host,
/// Cranelift's first: the CPU's own instructions and, on arm64, the same in `f32x4` (x86's default
/// is that, so the goldens run it). `--cpu native` has FP16 on Apple's CPUs and recent Arm servers.
fn f16_paths() -> Vec<Vec<&'static str>> {
    let mut paths = vec![vec![]];
    if velt_codegen_llvm::available() {
        let llvm = ["--release", "--backend", "llvm", "--cpu"];
        paths.push([&llvm[..], &["native"]].concat());
        if cfg!(target_arch = "aarch64") {
            paths.push([&llvm[..], &["cortex-a53"]].concat());
        }
        if cfg!(target_arch = "x86_64") {
            // The default level has no F16C, and the fast goldens run debug builds only.
            paths.push([&llvm[..], &["x86-64-v2"]].concat());
        }
    }
    paths
}

/// The golden `name` built with `flags`, as a program in `root`.
fn built_golden(root: &Path, name: &str, flags: &[&str], at: usize) -> std::path::PathBuf {
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/std");
    let source = golden.join(format!("{name}.velt"));
    let exe = root.join(format!("{name}-{at}{}", std::env::consts::EXE_SUFFIX));
    let mut args = vec!["build"];
    args.extend(flags);
    args.extend([source.to_str().unwrap(), "-o", exe.to_str().unwrap()]);
    let o = velt(root, &args, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    exe
}

/// `f16x8`'s arithmetic gives the goldens' bits on each path (`--cpu` is not a golden's mode).
#[test]
fn f16_arithmetic_on_every_path_prints_the_goldens() {
    let dir = test_dir::TestDir::new();
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/std");
    for name in ["simd_half_arith", "simd_half_sweep", "simd_half_fma"] {
        let want = std::fs::read_to_string(golden.join(format!("{name}.out"))).unwrap();
        for (at, flags) in f16_paths().iter().enumerate() {
            let exe = built_golden(dir.path(), name, flags, at);
            let o = no_window::command(exe.to_str().unwrap()).output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{flags:?}");
        }
    }
}

/// `f32x8` gives the golden's bits on each path: Cranelift's two halves, the CPU's widest
/// registers (`native`: `ymm` where it has AVX), and the level whose legalization splits every
/// operation into halves. The golden compares each operation with `f32x4` on the halves and
/// prints lanes, so a path that computed a lane differently would show.
#[test]
// As `half_dot_products_on_this_cpu_print_the_golden`: `--cpu native` on GitHub's x86_64 Linux
// runners, #2938.
#[cfg_attr(all(target_os = "linux", target_arch = "x86_64"), ignore = "#2938")]
fn f32x8_on_every_path_prints_the_golden() {
    let dir = test_dir::TestDir::new();
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/std");
    let want = std::fs::read_to_string(golden.join("simd_f32x8.out")).unwrap();
    for (at, flags) in f16_paths().iter().enumerate() {
        let exe = built_golden(dir.path(), "simd_f32x8", flags, at);
        let o = no_window::command(exe.to_str().unwrap()).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{flags:?}");
    }
}

/// What `simd_half_sweep` prints for every pair of the 2^32, from FEAT_FP16's own instructions: the
/// same sweep in C with `arm_neon.h` (`clang -O2 -mcpu=apple-m1 -ffp-contract=off`), which agrees
/// with Node on the golden's sample.
const F16_EVERY_PAIR: &str = "\
add 6691 60078 14932 52373 17398 6313 45340 17661
sub 61413 9001 30597 47456 46560 48152 21932 39857
mul 3717 58994 20928 61334 8632 6273 14481 33192
div 13385 12245 24729 37292 11577 40563 57992 12845
min 26271 46567 53330 62277 3469 59280 43966 53799
max 2459 43491 17605 45940 37224 50709 35644 63782
eq 124320705 ne 3203141158 lt 3586748204 le 4158566134 gt 4176928514 ge 2841051895
sqrt 8851 3179 39004 27337 60597 50405 13888 9415
neg 21906 52337 45105 17308 34548 27764 12475 15965
abs 30586 47474 10500 59872 42431 36468 10527 12984
";

/// What `simd_half_fma` prints for 25M rounds, 200M triples, from FEAT_FP16's own `vfmaq_f16`: the
/// same program in C (`clang -O2 -mcpu=apple-m1 -ffp-contract=off`), which agrees with Node's exact
/// BigInt results on the golden's sample.
const F16_FMA_TRIPLES: &str = "\
random 30102 12179 16149 5876 28655 55336 4875 48198
edges 37941 30205 50573 61862 50573 61862 37941 30205
ties 44137 60087 5809 7558 60602 31225 27778 63189
fast 47104 19200 22092 25584 18048 18432 54764 58192
";

/// `golden` run with `argument` prints `want` on each path, in parallel.
fn f16_golden_with_argument(golden: &str, argument: &str, want: &str) {
    let dir = test_dir::TestDir::new();
    let root = dir.path();
    let paths = f16_paths();
    std::thread::scope(|s| {
        let runs: Vec<_> = paths
            .iter()
            .enumerate()
            .map(|(at, flags)| {
                s.spawn(move || {
                    let exe = built_golden(root, golden, flags, at);
                    let o = no_window::command(exe.to_str().unwrap())
                        .arg(argument)
                        .output()
                        .unwrap();
                    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
                    assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{flags:?}");
                })
            })
            .collect();
        for run in runs {
            run.join().expect("a path");
        }
    });
}

/// Every pair of patterns on each path: under a minute on LLVM's, about a quarter of an hour under
/// Cranelift.
#[test]
#[ignore = "every pair of the 2^32 on each path: about a quarter of an hour"]
fn f16_every_pair() {
    f16_golden_with_argument("simd_half_sweep", "1", F16_EVERY_PAIR);
}

/// 200M triples through `mulAdd` on each path.
#[test]
#[ignore = "200M triples on each path: a few minutes"]
fn f16_fma_triples() {
    f16_golden_with_argument("simd_half_fma", "25000000", F16_FMA_TRIPLES);
}

/// `f16x8.dotAdd` and `bf16x8.dotAdd` give the golden's bits with `--cpu native`, where the CPU's
/// own instructions come in (on Apple arm64, `fmlal` always and `bfdot` for `dotAddFast` from the
/// M2), and `dotAddFast`'s lanes still add up to the dot product.
#[test]
// On GitHub's x86_64 Linux runners the program built for `--cpu native` dies with no output now and
// then (likely SIGILL: the VM reports CPU features it doesn't run), #2938.
#[cfg_attr(all(target_os = "linux", target_arch = "x86_64"), ignore = "#2938")]
fn half_dot_products_on_this_cpu_print_the_golden() {
    if !velt_codegen_llvm::available() {
        return;
    }
    let dir = test_dir::TestDir::new();
    let root = dir.path();
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/std");
    let source = golden.join("simd_half_dot.velt");
    let exe = root.join(if cfg!(windows) { "app.exe" } else { "app" });
    let args = [
        "build",
        "--release",
        "--backend",
        "llvm",
        "--cpu",
        "native",
        source.to_str().unwrap(),
        "-o",
        exe.to_str().unwrap(),
    ];
    let o = velt(root, &args, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = no_window::command(exe.to_str().unwrap()).output().unwrap();
    let want = std::fs::read_to_string(golden.join("simd_half_dot.out")).unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), want);
}

/// velt/half's `dotBf16Fast` in a release build for any arm64 CPU asks at run time whether the
/// CPU has FEAT_BF16 and runs `bfdot` where it has (#3129): std's feature word (`velt_cpu_word`),
/// which the start-up check fills from the kernel's capability word on Linux, a sysctl on macOS.
/// It asks once for a dot product: the instruction is in a function compiled for it, with no
/// check in it. An x86-64 build has neither the instruction nor the question, and
/// `bf16x8.dotAddFast`, the step of a loop, asks nothing anywhere.
#[test]
fn dot_bf16_fast_asks_for_bfdot_once_at_run_time_on_arm64() {
    let dir = test_dir::TestDir::new();
    let root = dir.path();
    let dot = "import { dotBf16Fast } from \"velt/half\";\n\nfunction main() {\n  \
               const a: bf16[] = [1, 2, 3, 4, 5, 6, 7, 8];\n  \
               console.log(dotBf16Fast(a, a));\n}\n";
    let step = "import { bf16x8, f32x4 } from \"velt/simd\";\n\nfunction main() {\n  \
                const a: bf16[] = [1, 2, 3, 4, 5, 6, 7, 8];\n  \
                const r = bf16x8.load(a).dotAddFast(bf16x8.load(a), f32x4.splat(0));\n  \
                console.log(r.lane(0));\n}\n";
    std::fs::write(root.join("main.velt"), dot).unwrap();
    std::fs::write(root.join("step.velt"), step).unwrap();
    let ir_of = |file: &str, target: &str, cpu: &[&str]| {
        let args = ["build", "--release", "--target", target, "--emit", "llvm"];
        let o = velt(root, &[&args[..], cpu, &[file]].concat(), &[]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    };
    let ir = |target: &str| ir_of("main.velt", target, &[]);
    const BFDOT: &str = "call <16 x i8> @velt.simd.f32x4_bfdot(";
    const OTHER: &str = "call <16 x i8> @velt.simd.f32x4_dot_add_fast_bf16x8(";
    const BUILT_FOR: &str = "@velt.simd.has_bf16_arm()";
    // A read of the feature word (every program for these architectures stores it at start-up).
    const WORD: &str = "load i64, ptr @velt_cpu_word";
    // The body of the function whose definition line contains `name`.
    fn body<'a>(ir: &'a str, name: &str) -> &'a str {
        let at = ir
            .lines()
            .find(|l| l.starts_with("define") && l.contains(name))
            .unwrap_or_else(|| panic!("no {name} in\n{ir}"));
        let from = ir.find(at).unwrap();
        &ir[from..from + ir[from..].find("\n}\n").unwrap()]
    }
    let linux = ir("aarch64-unknown-linux-gnu");
    assert!(
        linux.contains(OTHER) && linux.contains(BUILT_FOR) && linux.contains(WORD),
        "{linux}"
    );
    assert!(linux.contains("call i64 @\"getauxval\"(i64 26)"), "{linux}");
    // The instruction's loop is compiled for the extension and has no check in it; no other
    // function has the instruction.
    let kernel = body(&linux, "sumBfdot");
    assert!(kernel.lines().next().unwrap().contains("+bf16"), "{kernel}");
    assert_eq!(kernel.matches(BFDOT).count(), 6, "{kernel}");
    assert!(
        !kernel.contains(BUILT_FOR) && !kernel.contains(WORD),
        "{kernel}"
    );
    assert_eq!(linux.matches(BFDOT).count(), 6, "{linux}");
    if velt_codegen_llvm::available() {
        // Built for a CPU that has it, the check is true without asking: no call of it is left.
        let n2 = ir_of(
            "main.velt",
            "aarch64-unknown-linux-gnu",
            &["--cpu", "neoverse-n2"],
        );
        assert!(n2.contains(BFDOT) && !n2.contains(BUILT_FOR), "{n2}");
        // And for one that has not (an M1's core), it is asked as in the default build.
        let a76 = ir_of(
            "main.velt",
            "aarch64-unknown-linux-gnu",
            &["--cpu", "cortex-a76"],
        );
        assert!(a76.contains(BUILT_FOR), "{a76}");
    }
    let mac = ir("aarch64-apple-darwin");
    assert!(mac.contains(BFDOT) && mac.contains(OTHER), "{mac}");
    assert!(mac.contains("@\"sysctlbyname\"("), "{mac}");
    let x86 = ir("x86_64-unknown-linux-gnu");
    assert!(x86.contains(OTHER), "{x86}");
    assert!(
        !x86.contains(BFDOT) && !x86.contains("llvm.aarch64"),
        "{x86}"
    );
    assert!(!x86.contains("getauxval") && !x86.contains(WORD), "{x86}");
    // The step asks nothing: a loop over it has no check to carry.
    for target in ["aarch64-unknown-linux-gnu", "aarch64-apple-darwin"] {
        let step = ir_of("step.velt", target, &[]);
        assert!(step.contains(OTHER), "{step}");
        assert!(!step.contains(BFDOT) && !step.contains(BUILT_FOR), "{step}");
        assert!(!step.contains(WORD), "{step}");
    }
}

/// `dotBf16Fast` and `dotBf16FastAt` print their golden in a release build for the default CPU
/// on both of their paths: as the CPU answers (`bfdot` on an arm64 CPU with FEAT_BF16), and with
/// the question turned off (`VELT_SIMD_DISABLE=clmul`), where it widens the lanes.
#[test]
fn dot_bf16_fast_on_both_paths_prints_the_golden() {
    if !velt_codegen_llvm::available() {
        return;
    }
    let dir = test_dir::TestDir::new();
    let root = dir.path();
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/std");
    let source = golden.join("simd_bf16_dot_fast.velt");
    let exe = root.join(if cfg!(windows) { "app.exe" } else { "app" });
    let args = [
        "build",
        "--release",
        "--backend",
        "llvm",
        source.to_str().unwrap(),
        "-o",
        exe.to_str().unwrap(),
    ];
    let o = velt(root, &args, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let want = std::fs::read_to_string(golden.join("simd_bf16_dot_fast.out")).unwrap();
    for disable in [None, Some("clmul")] {
        let mut cmd = no_window::command(exe.to_str().unwrap());
        cmd.env_remove("VELT_SIMD_DISABLE");
        if let Some(name) = disable {
            cmd.env("VELT_SIMD_DISABLE", name);
        }
        let o = cmd.output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{disable:?}");
    }
}
