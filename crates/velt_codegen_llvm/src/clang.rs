//! Compiling textual IR with the `clang` that `clang_search` chose.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::clang_probe::{
    named_clang, probe_limit, real_file, run_limited, try_compile_with, Ran, MIN_LLVM_MAJOR,
    PROBE_LIMIT,
};
use crate::clang_search::{clang, clang_version, forget_clang, rejected_clang};
use crate::clang_zig::Clang;
use crate::target::Target;
use crate::CodegenResult;

/// Compile `ir` to an object file for `target` and return its bytes; from `cache` when this clang
/// compiled the same IR with the same flags before (on this machine, in any build), else storing
/// it there. The IR is freed once clang has read it, before clang compiles it: a unit's text is
/// large, and several units are compiled at once.
pub(crate) fn compile_cached(
    ir: String,
    target: &Target,
    optimize: bool,
    cache: Option<&dyn velt_codegen_cl::CodeCache>,
) -> CodegenResult<(Vec<u8>, bool)> {
    let Some(clang) = clang() else {
        let what = rejected_clang().unwrap_or_else(|| "the LLVM backend needs clang".into());
        bail!(
            "{what}; set $VELT_CLANG, add clang {MIN_LLVM_MAJOR}+ to PATH, or install LLVM (e.g. \
             `winget install LLVM.LLVM`, `sudo apt install clang-18`, `brew install llvm`); or \
             use `--backend cranelift`"
        )
    };
    let mut args: Vec<String> = vec![if optimize { opt_flag() } else { "-O0" }.into()];
    args.extend(["-c", "-x", "ir", "-Wno-override-module"].map(String::from));
    args.push(format!("--target={}", target.clang_triple()));
    args.extend(target.cpu_arg());
    args.extend(target.deployment_target_arg().map(String::from));
    args.extend(target.thread_data_arg().map(String::from));
    if target.pic() {
        args.push("-fPIC".into());
    }
    // Not Android's: its loader takes the general model on x86_64.
    if target.library
        && target.triple.starts_with("x86_64")
        && target.os == crate::target::Os::Linux
        && !target.triple.contains("android")
    {
        // TLS descriptors, as arm64's default: a fourth of the general model's cost.
        args.push("-mtls-dialect=gnu2".into());
    }
    if target.outline_atomics() {
        args.push("-moutline-atomics".into());
    }
    if target.parts {
        args[0] = "-Os".into();
        args.extend(["-ffunction-sections", "-fdata-sections"].map(String::from));
    } else if optimize && target.function_sections() {
        args.push("-ffunction-sections".into());
        if target.data_sections {
            args.push("-fdata-sections".into());
        }
    }
    if target.to_ir {
        args.extend(["-S", "-emit-llvm"].map(String::from));
    }
    args.extend(["-", "-o", "-"].map(String::from));
    let key = cache.map(|_| object_key(&clang, clang_version().as_deref(), &args, &ir));
    if let (Some(cache), Some(key)) = (cache, &key) {
        if let Some(obj) = cache.get(key) {
            return Ok((obj, true));
        }
    }
    let mut cmd = clang.command();
    cmd.args(&args);
    let obj = run_piped(cmd, ir.into_bytes(), "clang").map_err(|e| {
        let named = unknown_cpu(e.clone(), target.cpu.as_deref());
        if named != e {
            return named;
        }
        blame(e, &clang, &args, &target.triple)
    })?;
    if let (Some(cache), Some(key)) = (cache, &key) {
        cache.put(key, &obj);
    }
    Ok((obj, false))
}

/// The key of the object `clang`, which says it is `version`, compiles from `ir` with `args`: this
/// clang ([`clang_id`], and the version it reports, with zig's version for zig's clang: a new clang
/// can sit behind the same file), its arguments (`-march=native` means this machine's CPU: the
/// cache is the machine's), and the IR, hashed as it is read (a key of 32 bytes is the cache's key
/// as it is), so the IR is not copied into it.
pub(crate) fn object_key(
    clang: &Clang,
    version: Option<&str>,
    args: &[String],
    ir: &str,
) -> [u8; 32] {
    let id = format!(
        "clang {} {} {version:?} {args:?} {}",
        clang_id(&clang.path),
        clang.zig,
        velt_codegen_cl::host_triple()
    );
    let mut key = blake3::Hasher::new();
    key.update(id.as_bytes());
    key.update(&[0]);
    key.update(ir.as_bytes());
    *key.finalize().as_bytes()
}

/// What the objects `clang` compiles are keyed by, besides its version: the file it is, with links
/// followed, so two links to one clang share objects; the name it is started as when that file
/// isn't named clang, as a program such as ccache picks what to run by it; and the file's size and
/// time.
pub(crate) fn clang_id(clang: &Path) -> String {
    let file = real_file(clang).unwrap_or_else(|| clang.to_path_buf());
    let name = (!named_clang(&file)).then(|| clang.file_name()).flatten();
    let meta = std::fs::metadata(&file).ok();
    let stamp = meta.map(|m| (m.len(), m.modified().ok()));
    format!("{file:?} {name:?} {stamp:?}")
}

/// The arm64 features clang lets code for `-mcpu=<cpu>` on `triple` use, as a mask over
/// `velt_codegen_cl::ARM_FEATURES`: from the macros it defines, once per CPU and process. Without
/// a clang, none (code then uses no feature beyond the baseline).
pub(crate) fn arm_features(triple: &str, cpu: &str) -> CodegenResult<u32> {
    static FEATURES: OnceLock<Mutex<HashMap<(String, String), u32>>> = OnceLock::new();
    let features = FEATURES.get_or_init(Default::default);
    let key = (triple.to_string(), cpu.to_string());
    if let Some(mask) = features.lock().ok().and_then(|f| f.get(&key).copied()) {
        return Ok(mask);
    }
    let Some(clang) = clang() else {
        return Ok(0);
    };
    let defines = cpu_macros(&clang, triple, "-mcpu", cpu, probe_limit())?;
    let mask = velt_codegen_cl::arm_features_from_macros(&defines);
    if let Ok(mut f) = features.lock() {
        f.insert(key, mask);
    }
    Ok(mask)
}

/// The x86 features clang lets code for `-march=<cpu>` on `triple` use, as a mask over
/// `velt_codegen_cl::X86_FEATURES`: from the macros it defines (`clang -dM -E`), once per CPU
/// and process. Without a clang, Cranelift's idea of the CPU (`velt build --emit llvm` needs no
/// clang; everything that compiles the IR does).
pub(crate) fn x86_features(triple: &str, cpu: &str) -> CodegenResult<u32> {
    static FEATURES: OnceLock<Mutex<HashMap<(String, String), u32>>> = OnceLock::new();
    let features = FEATURES.get_or_init(Default::default);
    let key = (triple.to_string(), cpu.to_string());
    if let Some(mask) = features.lock().ok().and_then(|f| f.get(&key).copied()) {
        return Ok(mask);
    }
    let Some(clang) = clang() else {
        return velt_codegen_cl::required_features(triple, Some(cpu));
    };
    let defines = cpu_macros(&clang, triple, "-march", cpu, probe_limit())?;
    let mask = velt_codegen_cl::x86_features_from_macros(&defines);
    if let Ok(mut f) = features.lock() {
        f.insert(key, mask);
    }
    Ok(mask)
}

/// The half-precision instructions a CPU has beyond the conversions (`Target::half_ops`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HalfOps {
    /// Arm's `fmlal`/`fmlal2` (FEAT_FHM).
    pub fhm: bool,
    /// A bf16 dot product: Arm's `bfdot` (FEAT_BF16), or x86's `vdpbf16ps` on 128-bit vectors
    /// (AVX512-BF16 with AVX512VL).
    pub bf16: bool,
    /// Lane arithmetic on `<8 x half>`: Arm's FEAT_FP16, or x86's AVX512-FP16 with AVX512VL.
    pub fp16: bool,
}

/// What clang lets code for `cpu` on `triple` use of the half-precision instructions: from the
/// macros it defines, once per CPU and process, for `native` as for a name. Without a clang,
/// none (`velt build --emit llvm` needs no clang; everything that compiles the IR does).
pub(crate) fn half_ops(triple: &str, cpu: &str) -> CodegenResult<HalfOps> {
    static FEATURES: OnceLock<Mutex<HashMap<(String, String), HalfOps>>> = OnceLock::new();
    let features = FEATURES.get_or_init(Default::default);
    let key = (triple.to_string(), cpu.to_string());
    if let Some(dot) = features.lock().ok().and_then(|f| f.get(&key).copied()) {
        return Ok(dot);
    }
    let Some(clang) = clang() else {
        return Ok(HalfOps::default());
    };
    let x86 = triple.starts_with("x86_64");
    let flag = if x86 { "-march" } else { "-mcpu" };
    let defines = cpu_macros(&clang, triple, flag, cpu, probe_limit())?;
    let dot = half_ops_from_macros(&defines, x86);
    if let Ok(mut f) = features.lock() {
        f.insert(key, dot);
    }
    Ok(dot)
}

/// The macros `clang` defines for C on `triple` with `flag` (`-mcpu`, `-march`) set to `cpu`
/// (`clang -dM -E`), given `limit` to answer, as the probes are.
pub(crate) fn cpu_macros(
    clang: &Clang,
    triple: &str,
    flag: &str,
    cpu: &str,
    limit: Duration,
) -> CodegenResult<String> {
    let mut cmd = clang.command();
    cmd.args(["-dM", "-E", "-x", "c"])
        .arg(format!("--target={}", crate::target::clang_triple(triple)))
        .arg(format!("{flag}={cpu}"))
        .arg("-")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match run_limited(cmd, limit) {
        Ran::Exited(status, out, _) if status.success() => {
            Ok(String::from_utf8_lossy(&out).into_owned())
        }
        Ran::Exited(_, _, err) => Err(unknown_cpu(
            format!(
                "codegen: `clang {flag}={cpu}` failed:\n{}",
                String::from_utf8_lossy(&err)
            ),
            Some(cpu),
        )),
        Ran::NotStarted(e) => Err(format!(
            "codegen: cannot run `{}`: {e}",
            clang.path.display()
        )),
        Ran::TimedOut => Err(format!(
            "codegen: `{}` did not say what `{flag}={cpu}` has within {limit:?}",
            clang.path.display(),
        )),
    }
}

/// What the macros in `defines` (clang's `-dM -E` output) say of the half-precision instructions.
fn half_ops_from_macros(defines: &str, x86: bool) -> HalfOps {
    let has = |name: &str| {
        defines
            .lines()
            .filter_map(|l| l.strip_prefix("#define ")?.split_whitespace().next())
            .any(|m| m == name)
    };
    if x86 {
        HalfOps {
            fhm: false,
            bf16: has("__AVX512BF16__") && has("__AVX512VL__"),
            fp16: has("__AVX512FP16__") && has("__AVX512VL__"),
        }
    } else {
        HalfOps {
            fhm: has("__ARM_FEATURE_FP16_FML"),
            bf16: has("__ARM_FEATURE_BF16_VECTOR_ARITHMETIC"),
            fp16: has("__ARM_FEATURE_FP16_VECTOR_ARITHMETIC"),
        }
    }
}

/// `err` from a failed compile by `clang` with `args`, as what it means. Generated IR that clang
/// rejects is the compiler's bug, but a clang that can't run, or doesn't have the target, fails on
/// any IR. So it is tried on the smallest IR: failing that too says it's the clang. Then what is
/// known about it is taken back, since the file can be the same when what it needs has gone: the
/// next build asks it again and can pass it over. This one has no other clang to go to, because
/// its keys name this one.
fn blame(err: String, clang: &Clang, args: &[String], triple: &str) -> String {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let Err(failure) = try_compile_with(clang.command(), &args, PROBE_LIMIT) else {
        return err;
    };
    forget_clang();
    format!(
        "the clang in use, `{}` ({}), can't compile for `{triple}`, whatever the program: {}; set \
         $VELT_CLANG to a clang {MIN_LLVM_MAJOR}+ that can, or use `--backend cranelift`",
        clang.path.display(),
        clang_version().as_deref().unwrap_or("version unknown"),
        failure.into_text()
    )
}

/// `err` from clang, as the user's error when it is that clang does not know the CPU `cpu` (a
/// name newer than the clang in use: the names are checked before, `cpu_names.rs`).
fn unknown_cpu(err: String, cpu: Option<&str>) -> String {
    match cpu {
        Some(cpu) if err.contains("unknown target CPU") => {
            let clang = clang()
                .map(|c| c.path.display().to_string())
                .unwrap_or_default();
            format!(
                "the clang in use (`{clang}`) does not know CPU `{cpu}`: use a newer clang \
                 ($VELT_CLANG) or name another CPU"
            )
        }
        _ => err,
    }
}

/// Run an LLVM tool that reads its input from stdin and writes its output to stdout (`-` for
/// both), and return the output. Nothing goes through files: a scratch file just written by a
/// tool could be unreadable for a moment on Windows (another process, a virus scanner, still
/// holding it), and a scratch path can collide with one a crashed process left behind. An owned
/// `input` is freed as soon as the tool has read it.
pub(crate) fn run_piped(
    mut cmd: Command,
    input: impl AsRef<[u8]> + Send,
    name: &str,
) -> CodegenResult<Vec<u8>> {
    let program = cmd.get_program().to_owned();
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            format!(
                "codegen: cannot run `{}`: {e}",
                Path::new(&program).display()
            )
        })?;
    let mut stdin = child.stdin.take().expect("ICE: stdin is piped");
    // Feed the input from another thread while the output is read here: a tool may write
    // before it has read everything, and both pipes have small buffers.
    let (out, fed) = std::thread::scope(|scope| {
        // `stdin` is closed and `input` freed when the feeder is done.
        let feeder = scope.spawn(move || stdin.write_all(input.as_ref()));
        let out = child.wait_with_output();
        let fed = feeder.join().expect("ICE: the stdin feeder panicked");
        out.map(|out| (out, fed))
    })
    .map_err(|e| {
        format!(
            "codegen: cannot run `{}`: {e}",
            Path::new(&program).display()
        )
    })?;
    if !out.status.success() {
        bail!("{}", failed(name, out.status, &out.stderr));
    }
    // A tool that failed may stop reading: then its error above is reported, not the broken
    // pipe. One that succeeded without reading all of its input compiled only part of it.
    fed.map_err(|e| format!("codegen: cannot write the IR to {name}: {e}"))?;
    Ok(out.stdout)
}

/// What to say of the tool `name` that ended with `status`. One that a signal ended found no fault
/// in the IR: the system stops the largest process when the memory runs out, and that is the tool
/// with a large program in one piece.
fn failed(name: &str, status: std::process::ExitStatus, stderr: &[u8]) -> String {
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    #[cfg(not(unix))]
    let signal = None::<i32>.filter(|_| status.code().is_none());
    match signal {
        Some(signal) => format!(
            "codegen: {name} was ended by signal {signal} before it was done, which the system does \
             when the memory runs out: $VELT_CODEGEN_UNITS=<count> compiles the program in that \
             many parts, each of which takes less\n{}",
            String::from_utf8_lossy(stderr)
        ),
        None => format!(
            "codegen: {name} failed on the generated IR (this is a compiler bug):\n{}",
            String::from_utf8_lossy(stderr)
        ),
    }
}

/// clang's optimization flag for release builds: `-O3`, or `$VELT_LLVM_OPT` (`1`, `2`, `3`, `s`
/// or `z`, with or without the `-O`) to trade code speed for compile time.
pub fn opt_flag() -> &'static str {
    static FLAG: OnceLock<&'static str> = OnceLock::new();
    FLAG.get_or_init(|| {
        let level = std::env::var("VELT_LLVM_OPT").unwrap_or_default();
        parse_opt_level(&level).unwrap_or("-O3")
    })
}

fn parse_opt_level(level: &str) -> Option<&'static str> {
    Some(match level.trim().trim_start_matches("-O") {
        "1" => "-O1",
        "2" => "-O2",
        "3" => "-O3",
        "s" => "-Os",
        "z" => "-Oz",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tool the system ended is not said to have found a fault in the IR.
    #[cfg(unix)]
    #[test]
    fn a_tool_a_signal_ended_is_told_apart() {
        let ends = |how: &str| {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", how]);
            run_piped(cmd, b"", "llc").unwrap_err().to_string()
        };
        let said = ends("kill -9 $$");
        assert!(said.contains("signal 9"), "{said}");
        assert!(said.contains("VELT_CODEGEN_UNITS"), "{said}");
        assert!(!said.contains("compiler bug"), "{said}");
        assert!(ends("exit 3").contains("compiler bug"));
    }

    #[test]
    fn half_ops_are_what_clang_defines() {
        let dot = |text, x86| half_ops_from_macros(text, x86);
        let none = HalfOps::default();
        assert_eq!(dot("#define __FOO__ 1\n", false), none);
        assert_eq!(dot("#define __ARM_FEATURE_FP16_FML 1\n", true), none);
        assert_eq!(
            dot("#define __ARM_FEATURE_FP16_FML 1\n", false),
            HalfOps { fhm: true, ..none }
        );
        assert_eq!(
            dot("#define __ARM_FEATURE_BF16_VECTOR_ARITHMETIC 1\n", false),
            HalfOps { bf16: true, ..none }
        );
        assert_eq!(
            dot("#define __ARM_FEATURE_FP16_VECTOR_ARITHMETIC 1\n", false),
            HalfOps { fp16: true, ..none }
        );
        // Arm's scalar-only macro is not the vectors'.
        assert_eq!(
            dot("#define __ARM_FEATURE_FP16_SCALAR_ARITHMETIC 1\n", false),
            none
        );
        // x86's 128-bit forms need AVX512VL as well.
        assert_eq!(dot("#define __AVX512BF16__ 1\n", true), none);
        assert_eq!(
            dot("#define __AVX512BF16__ 1\n#define __AVX512VL__ 1\n", true),
            HalfOps { bf16: true, ..none }
        );
        assert_eq!(dot("#define __AVX512FP16__ 1\n", true), none);
        assert_eq!(
            dot("#define __AVX512FP16__ 1\n#define __AVX512VL__ 1\n", true),
            HalfOps { fp16: true, ..none }
        );
    }

    #[test]
    fn named_cpus_have_the_features_clang_gives_them() {
        if clang().is_none() {
            return;
        }
        let names = |mask: u32| {
            (0..velt_codegen_cl::X86_FEATURES.len())
                .filter(|b| mask & 1 << b != 0)
                .map(|b| velt_codegen_cl::X86_FEATURES[b].0)
                .collect::<Vec<_>>()
        };
        let linux = "x86_64-unknown-linux-gnu";
        // Cranelift's presets of these have no AVX2 (nor MOVBE and F16C): clang's do.
        for cpu in ["alderlake", "znver4", "haswell"] {
            let has = names(x86_features(linux, cpu).unwrap());
            for f in ["AVX", "AVX2", "MOVBE", "F16C", "POPCNT"] {
                assert!(has.contains(&f), "{cpu}: {f} in {has:?}");
            }
        }
        let skx = names(x86_features(linux, "skylake-avx512").unwrap());
        assert!(
            skx.contains(&"AVX512BW") && skx.contains(&"AVX512CD"),
            "{skx:?}"
        );
        assert!(!names(x86_features(linux, "core2").unwrap()).contains(&"SSE4.1"));
        let err = "clang: error: unknown target CPU 'apple-m9'".to_string();
        let msg = unknown_cpu(err.clone(), Some("apple-m9"));
        assert!(msg.contains("does not know CPU `apple-m9`"), "{msg}");
        assert_eq!(unknown_cpu(err.clone(), None), err);
        assert_eq!(unknown_cpu("other".into(), Some("znver4")), "other");
    }

    #[test]
    fn optimization_levels() {
        assert_eq!(parse_opt_level("2"), Some("-O2"));
        assert_eq!(parse_opt_level("-O2"), Some("-O2"));
        assert_eq!(parse_opt_level(" s "), Some("-Os"));
        assert_eq!(parse_opt_level(""), None);
        assert_eq!(parse_opt_level("fast"), None);
    }
}
