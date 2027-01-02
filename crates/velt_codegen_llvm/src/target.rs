//! Target triples: validation (the Cranelift backend's set plus the WebAssembly targets only this
//! backend supports) and the per-target function attributes that the Cranelift ISA settings
//! correspond to.
//!
//! The module carries no `target datalayout` line on purpose: clang fills in the layout of the
//! LLVM it ships, while a hard-coded string would be rejected ("data layout mismatch") as soon
//! as a newer LLVM changes the canonical layout for a target.

use velt_common::target::System;

use crate::CodegenResult;

/// The operating systems / object formats the backend supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Os {
    /// COFF, MSVC ABI.
    Windows,
    /// Mach-O: macOS, and iOS ([`Target::is_ios`]).
    Darwin,
    /// ELF.
    Linux,
    /// WebAssembly with WASI preview 1 (`wasm32-wasip1`): runs under wasmtime & co.
    Wasi,
    /// WebAssembly without an OS (`wasm32-unknown-unknown`): the browser, with JS glue.
    WasmBrowser,
}

/// A validated target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    /// The triple as given (or the host triple).
    pub triple: String,
    pub os: Os,
    /// `--cpu` (`velt_codegen_cl::check_cpu`); `None`: the default ([`Target::cpu_arg`]).
    pub cpu: Option<String>,
    /// The CPU features code may use without checking, and that the start-up check checks:
    /// `--cpu`'s, a mask over `velt_codegen_cl::X86_FEATURES` on x86-64 and `ARM_FEATURES` on
    /// arm64.
    pub cpu_features: u32,
    /// The half-precision instructions `--cpu` has. They are not `cpu_features`: the start-up
    /// check knows nothing of them, so a program built for them stops with an illegal
    /// instruction on a CPU without them.
    pub half_ops: crate::clang::HalfOps,
    /// Float locals that the same operation is done on lane by lane share a vector slot
    /// (`function::lanes`). Off on WebAssembly, whose functions have no vector instructions
    /// unless the program uses `velt/simd`; tests turn it off to compare.
    pub lanes: bool,
    /// The object is one the link takes parts of ([`crate::emit_parts_object`]): a section per
    /// function and per constant on every system, and code for size.
    pub parts: bool,
    /// Compile to optimized LLVM text instead of an object.
    pub to_ir: bool,
    /// The object gets a section per constant, beside [`Target::function_sections`]
    /// ([`crate::emit_hook_object`]).
    pub data_sections: bool,
    /// The object goes into a library another program loads (`CodegenOptions::library`).
    pub library: bool,
    /// A WebAssembly program of several threads ([`THREADS`]): its memory is shared, so atomic
    /// operations are the engine's atomic instructions and each thread has its own thread-local
    /// values. `triple` is LLVM's, without the suffix.
    pub threads: bool,
}

/// What a WebAssembly target's name ends with when the program runs on several threads.
const THREADS: &str = "-threads";

/// Validate `target` (empty / `native` / `host` = the host triple).
pub(crate) fn normalize(target: &str) -> CodegenResult<Target> {
    let target = target.trim();
    let triple = if target.is_empty() || target == "native" || target == "host" {
        crate::host_triple()
    } else {
        target.to_string()
    };
    if let Some(os) = wasm_os(&triple) {
        let plain = triple.strip_suffix(THREADS).map(str::to_string);
        return Ok(Target {
            threads: plain.is_some(),
            triple: plain.unwrap_or(triple),
            os,
            cpu: None,
            cpu_features: 0,
            half_ops: crate::clang::HalfOps::default(),
            lanes: false,
            parts: false,
            to_ir: false,
            data_sections: false,
            library: false,
        });
    }
    let mut parts = triple.split('-');
    let arch = parts.next().unwrap_or_default();
    let rest: Vec<&str> = parts.collect();
    let arch_ok = matches!(arch, "x86_64" | "aarch64" | "arm64");
    if let Some(why) = velt_common::target::refusal(&triple) {
        return Err(format!("codegen: {why}"));
    }
    let os = match System::of(&triple) {
        Some(System::Windows) => Some(Os::Windows),
        Some(System::MacOs | System::Ios { .. }) => Some(Os::Darwin),
        Some(System::Linux | System::Android) => Some(Os::Linux),
        _ => None,
    };
    let msvc_ok = os != Some(Os::Windows) || !rest.iter().any(|p| p.starts_with("gnu"));
    match os {
        Some(os) if arch_ok && msvc_ok && !rest.is_empty() => Ok(Target {
            cpu_features: velt_codegen_cl::required_features(&triple, None)?,
            half_ops: default_half_ops(&triple, arch),
            lanes: true,
            parts: false,
            to_ir: false,
            data_sections: false,
            library: false,
            threads: false,
            triple,
            os,
            cpu: None,
        }),
        _ => Err(format!(
            "codegen: unsupported target `{triple}` (supported: x86_64/aarch64 × windows-msvc, \
             apple-darwin, unknown-linux-gnu; wasm32-wasip1, wasm32-unknown-unknown)"
        )),
    }
}

/// `triple` as clang takes it ([`velt_common::target::clang_triple`]).
pub(crate) fn clang_triple(triple: &str) -> String {
    use velt_common::target;
    target::clang_triple(triple, &target::ios_oldest())
}

/// The half-precision instructions of every CPU of a target with no `--cpu`: Apple arm64's have
/// `fmlal` (FEAT_FHM, M1 and later) and lane arithmetic (FEAT_FP16), and not all have `bfdot`
/// (FEAT_BF16, M2 and later). iOS runs on older processors, which lack them all ([`on_a_mac`]).
fn default_half_ops(triple: &str, arch: &str) -> crate::clang::HalfOps {
    let mac = on_a_mac(triple) && arch != "x86_64";
    crate::clang::HalfOps {
        fhm: mac,
        bf16: false,
        fp16: mac,
    }
}

/// Whether a program for `triple` runs on a Mac's processor: one for macOS, or for the iOS
/// simulator. An iPad with iOS 17 may have an A10, which is ARMv8.1.
fn on_a_mac(triple: &str) -> bool {
    matches!(
        System::of(triple),
        Some(System::MacOs | System::Ios { simulator: true })
    )
}

/// The WebAssembly targets: `wasm32-wasip1` (`wasm32-wasi` is its older name) and
/// `wasm32-unknown-unknown`.
fn wasm_os(triple: &str) -> Option<Os> {
    match triple {
        "wasm32-wasip1" | "wasm32-wasi" | "wasm32-unknown-wasip1" => Some(Os::Wasi),
        "wasm32-unknown-unknown" | "wasm32-unknown-unknown-threads" => Some(Os::WasmBrowser),
        _ => None,
    }
}

/// Whether `target` is one of the WebAssembly targets (for the driver: they need this backend
/// and the wasm linker).
pub fn is_wasm(target: &str) -> bool {
    wasm_os(target.trim()).is_some()
}

/// Whether this backend's code for `target` calls the outline-atomics helpers (`__aarch64_*`,
/// [`Target::outline_atomics`]), which a link has from velt_support's archive (compiler-rt's
/// `lse.S` in it) or libgcc's; the bundled linker's kit has no libgcc archive. For the driver:
/// objects of this backend go into a debug
/// link only where this is false. `false` for a target this backend does not know.
pub fn calls_outline_atomics(target: &str) -> bool {
    normalize(target).is_ok_and(|t| t.outline_atomics())
}

impl Target {
    /// Attributes shared by every defined function:
    /// - Apple's arm64/x86_64 ABIs expect frame pointers (clang's darwin default is non-leaf);
    /// - ELF/Mach-O get inline stack probes (no dependency on `__rust_probestack`); Windows
    ///   keeps LLVM's default `__chkstk` probing, which the MSVC CRT provides.
    /// - WebAssembly has no native stack to probe and no unwind tables.
    pub fn function_attributes(&self) -> Vec<&'static str> {
        if self.is_wasm() {
            // A level for size (`$VELT_LLVM_OPT`) is these attributes and `opt -O2` (`llc.rs`).
            return match crate::clang::opt_flag() {
                "-Os" => vec!["nounwind", "optsize"],
                "-Oz" => vec!["nounwind", "optsize", "minsize"],
                _ => vec!["nounwind"],
            };
        }
        let mut attrs = vec!["uwtable"];
        if self.parts {
            // `-Os` gives them to the functions of C, not to those of IR.
            attrs.extend(["minsize", "optsize"]);
        }
        if self.os == Os::Darwin {
            attrs.push("\"frame-pointer\"=\"non-leaf\"");
        }
        if self.os != Os::Windows {
            attrs.push("\"probe-stack\"=\"inline-asm\"");
        }
        attrs
    }

    /// clang flag pinning the oldest macOS for a versionless Darwin triple. clang otherwise
    /// records the build machine's OS in the object, and linking it into an executable for an
    /// older minimum makes ld warn and the program require the newer OS. Same minimums as rustc
    /// and the Cranelift backend: 11.0 on arm64, 10.12 on x86_64.
    pub fn deployment_target_arg(&self) -> Option<&'static str> {
        let os_part = self.triple.split('-').nth(2).unwrap_or_default();
        if self.os != Os::Darwin || self.is_ios() || os_part.chars().any(|c| c.is_ascii_digit()) {
            return None;
        }
        Some(if self.triple.starts_with("x86_64") {
            "-mmacosx-version-min=10.12"
        } else {
            "-mmacosx-version-min=11.0"
        })
    }

    /// Whether the program is one for iOS. The simulator's run on a Mac's processor, so they have
    /// all that macOS' have.
    fn is_ios(&self) -> bool {
        matches!(System::of(&self.triple), Some(System::Ios { .. }))
    }

    /// The triple clang compiles for, with the oldest system for iOS
    /// ([`Target::deployment_target_arg`] is macOS's).
    pub fn clang_triple(&self) -> String {
        clang_triple(&self.triple)
    }

    /// clang flag for real thread data on Android: without an API level in the triple clang takes one
    /// that had none, and emulates it with calls no library of a program has.
    pub fn thread_data_arg(&self) -> Option<&'static str> {
        (System::of(&self.triple) == Some(System::Android)).then_some("-fno-emulated-tls")
    }

    /// Whether code for this target must be position independent (PIE executables).
    pub fn pic(&self) -> bool {
        !matches!(self.os, Os::Windows | Os::Wasi | Os::WasmBrowser)
    }

    /// `self` building for CPU `cpu` (`--cpu`), checked against the target. WebAssembly
    /// targets have no CPU choice and ignore it.
    pub fn with_cpu(mut self, cpu: Option<&str>) -> CodegenResult<Target> {
        if self.is_wasm() {
            return Ok(self);
        }
        self.cpu_features = crate::required_features(&self.triple, cpu)?;
        self.half_ops = match cpu {
            None | Some("baseline") => {
                let arch = self.triple.split('-').next().unwrap_or_default();
                default_half_ops(&self.triple, arch)
            }
            // An x86 level names no CPU with these, so there is no need to ask clang.
            Some(c) if c.starts_with("x86-64") => crate::clang::HalfOps::default(),
            Some(c) => crate::clang::half_ops(&self.triple, c)?,
        };
        self.cpu = cpu.map(str::to_string);
        Ok(self)
    }

    /// clang's CPU flag: on x86_64 `-march=` the CPU (`velt_codegen_cl::DEFAULT_X86_CPU` unless
    /// `--cpu` names one; `baseline` is clang's `x86-64`), elsewhere `-mcpu=` a CPU `--cpu` names
    /// (none for the baseline, the target's default). WebAssembly takes none.
    pub fn cpu_arg(&self) -> Option<String> {
        let cpu = self.cpu.as_deref();
        if self.is_wasm() {
            None
        } else if self.triple.starts_with("x86_64") {
            let cpu = match cpu.unwrap_or(velt_codegen_cl::DEFAULT_X86_CPU) {
                "baseline" => "x86-64",
                c => c,
            };
            Some(format!("-march={cpu}"))
        } else {
            cpu.filter(|c| *c != "baseline")
                .map(|c| format!("-mcpu={c}"))
        }
    }

    /// Whether `Math.floor`, `Math.ceil` and `Math.trunc` round through a conversion to `i64`
    /// (`rounding.rs`): an x86-64 CPU without SSE4.1 (`--cpu baseline`) has no rounding
    /// instruction (`roundsd`), so `llvm.floor` & co. would be calls into the C runtime. A CPU name
    /// has what clang gives it ([`crate::required_features`]).
    pub fn rounds_by_conversion(&self) -> bool {
        const SSE41: u32 = 1 << 2;
        self.triple.starts_with("x86_64") && self.cpu_features & SSE41 == 0
    }

    /// Whether the target has a float minimum and maximum as JS defines them (arm64's `fmin` and
    /// `fmax`, WebAssembly's `f32.min` and `f32.max`): x86-64's `minss` gives its second operand
    /// for a NaN and for two zeros.
    pub fn float_minimum(&self) -> bool {
        !self.triple.starts_with("x86_64")
    }

    /// Whether read-modify-writes call libgcc's / compiler-rt's `__aarch64_*` helpers, which use
    /// the LSE instructions when the CPU has them (clang's `-moutline-atomics`, as Rust's
    /// arm64 Linux targets): generic armv8-a has no LSE, so inline code would be LL/SC loops on
    /// every CPU. Apple arm64 always has LSE and gets the instructions inline.
    pub fn outline_atomics(&self) -> bool {
        self.os == Os::Linux && self.has_neon()
    }

    /// Whether an optimized object gets a section per function (clang's `-ffunction-sections`):
    /// on Linux, where the release link puts the functions a program runs to start and idle first
    /// (velt_link `startup_order`), which it can do only with a section of each function's own.
    /// Not on Windows, whose release link folds the identical functions that have one (`/OPT:ICF`):
    /// the cycle collector tells the types of objects apart by the addresses of their trace glue
    /// (velt_vir `glue/cycle_desc.rs`), and two types' may be the same code. Two functions of a
    /// program with the same body are told apart by their addresses too (`===`; velt_vir
    /// `module_state/fixed.rs`, the golden `lang/module_fn_const_compared`).
    pub fn function_sections(&self) -> bool {
        self.os == Os::Linux
    }

    /// Whether every CPU code for this target runs on has Arm's dot-product instructions
    /// (`sdot`/`udot`, FEAT_DotProd): Apple arm64 Macs (macOS and the iOS simulator), whose every
    /// CPU, M1 and later, has them. Other arm64 CPUs may lack them (ARMv8.2 made them optional).
    /// That holds for Apple arm64 with no `--cpu` (or `baseline`, clang's default there, Apple
    /// M1); a `--cpu` names the CPU instead, which has them or not as clang says
    /// (`required_features`): `native` on one or a CPU name with them gives them on any arm64
    /// target, `--cpu cortex-a53` takes them away on Apple's too.
    pub fn has_dotprod(&self) -> bool {
        const DOTPROD: u32 = 1;
        let apple_default =
            on_a_mac(&self.triple) && matches!(self.cpu.as_deref(), None | Some("baseline"));
        self.has_neon() && (apple_default || self.cpu_features & DOTPROD != 0)
    }

    /// The bytes of the widest float vector register every CPU the code runs on has, the
    /// largest chunk of a lane slot (`function::lanes`): 32 on x86-64 with AVX (`--cpu`
    /// x86-64-v3 and later), else 16 (SSE2's xmm, arm64's NEON). A wider chunk is several
    /// registers that LLVM moves as a whole: x86-64's 16 xmm registers ran out on an F64x8.
    pub(crate) fn vector_bytes(&self) -> u32 {
        if self.has_avx() {
            32
        } else {
            16
        }
    }

    /// Whether the code is for x86-64 CPUs that all have AVX (`--cpu` x86-64-v3 and later).
    fn has_avx(&self) -> bool {
        let avx = velt_codegen_cl::X86_FEATURES
            .iter()
            .position(|(name, _)| *name == "AVX")
            .map_or(0, |bit| 1u32 << bit);
        self.triple.starts_with("x86_64") && avx != 0 && self.cpu_features & avx != 0
    }

    /// Whether a dot product is one vector multiply (`function::lanes`): where instructions
    /// leave their operands as they were (arm64, x86-64 with AVX). SSE2's overwrite the first
    /// one, so taking the lanes of the products out again costs register copies the scalar
    /// multiplies don't need, and LLVM's SLP vectorizer pairs those across dot products
    /// (`bench/nbody`'s hot loop: 354 instructions instead of 343).
    pub(crate) fn vector_dots(&self) -> bool {
        self.has_neon() || self.has_avx()
    }

    /// What the SIMD helpers may use of the CPUs code for this target runs on.
    pub(crate) fn simd_caps(&self) -> crate::simd::Caps {
        crate::simd::Caps {
            dotprod: self.has_dotprod(),
            fhm: self.has_neon() && self.half_ops.fhm,
            bf16_dot: self.half_ops.bf16,
            fp16: self.half_ops.fp16,
            half: self.half_native(),
        }
    }

    /// Which f16 conversions have an instruction on every CPU the code runs on (`half.rs`):
    /// all three on arm64 (`fcvt`, base ARMv8), f16 <-> f32 on x86 where `--cpu`'s features hold
    /// F16C (x86-64-v3 and later), none elsewhere (x86-64-v2, the default; wasm).
    pub(crate) fn half_native(&self) -> crate::half::HalfNative {
        use crate::half::HalfNative;
        // F16C's bit, by name in the shared x86 feature list (rt_abi.md "CPU check").
        let f16c = velt_codegen_cl::X86_FEATURES
            .iter()
            .position(|(name, _)| *name == "F16C")
            .map_or(0, |bit| 1u32 << bit);
        if self.has_neon() {
            HalfNative::All
        } else if self.triple.starts_with("x86_64") && f16c != 0 && self.cpu_features & f16c != 0 {
            HalfNative::F32
        } else {
            HalfNative::None
        }
    }

    /// The function attributes of code compiled for the baseline CPU whatever `--cpu` says
    /// (`vir::Function::baseline`, std's start-up check of the CPU, and the helpers it inlines):
    /// on x86-64 clang's `x86-64` with its own features only; on arm64 the target's default CPU,
    /// where `--cpu` names another. `None` where code is for the baseline already (WebAssembly,
    /// an arm64 build without `--cpu`).
    pub fn baseline_attributes(&self) -> Option<&'static str> {
        let named = self.cpu.as_deref().filter(|c| *c != "baseline");
        if self.is_wasm() {
            None
        } else if self.triple.starts_with("x86_64") {
            Some(" \"target-cpu\"=\"x86-64\" \"target-features\"=\"+cx8,+fxsr,+mmx,+sse,+sse2,+x87\"")
        } else if named.is_none() {
            None
        } else if self.is_ios() && !on_a_mac(&self.triple) {
            // What clang compiles for where nothing names a processor.
            Some(" \"target-cpu\"=\"apple-a7\" \"target-features\"=\"+neon\"")
        } else if self.os == Os::Darwin {
            Some(" \"target-cpu\"=\"apple-m1\" \"target-features\"=\"+neon\"")
        } else {
            Some(" \"target-cpu\"=\"generic\" \"target-features\"=\"+neon,+fp-armv8\"")
        }
    }

    /// Whether the target has NEON (`simd.rs` counts mask lanes with its widening sum).
    pub fn has_neon(&self) -> bool {
        self.triple.starts_with("aarch64") || self.triple.starts_with("arm64")
    }

    /// Whether this is a WebAssembly target.
    pub fn is_wasm(&self) -> bool {
        matches!(self.os, Os::Wasi | Os::WasmBrowser)
    }

    /// Whether VIR's 64-bit `Ptr` slots in memory hold narrower machine pointers. VIR lays out
    /// memory with 8-byte pointers (vir.rs), but `wasm32` addresses are 32-bit: such targets
    /// keep the VIR layout and store each pointer zero-extended to 64 bits, loading it back
    /// with a truncation (see `function::place`). Registers and call signatures use the
    /// machine `ptr`, so the runtime's C ABI takes ordinary pointers.
    pub fn wide_pointer_slots(&self) -> bool {
        self.triple.starts_with("wasm32")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_triples() {
        for t in [
            "x86_64-pc-windows-msvc",
            "aarch64-pc-windows-msvc",
            "x86_64-apple-darwin",
            "aarch64-apple-darwin",
            "aarch64-apple-ios",
            "aarch64-apple-ios-sim",
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu",
        ] {
            assert_eq!(normalize(t).unwrap().triple, t);
        }
        assert_eq!(normalize("").unwrap().triple, crate::host_triple());
        assert_eq!(normalize("x86_64-pc-windows-msvc").unwrap().os, Os::Windows);
    }

    #[test]
    fn wasm_triples() {
        let wasi = normalize("wasm32-wasip1").unwrap();
        assert_eq!(wasi.os, Os::Wasi);
        assert!(wasi.is_wasm() && wasi.wide_pointer_slots() && !wasi.pic());
        assert_eq!(normalize("wasm32-wasi").unwrap().os, Os::Wasi);
        let web = normalize("wasm32-unknown-unknown").unwrap();
        assert_eq!(web.os, Os::WasmBrowser);
        assert_eq!(web.function_attributes(), ["nounwind"]);
        assert!(normalize("aarch64-unknown-linux-gnu")
            .unwrap()
            .outline_atomics());
        assert!(!normalize("aarch64-apple-darwin").unwrap().outline_atomics());
        assert!(!normalize("x86_64-unknown-linux-gnu")
            .unwrap()
            .outline_atomics());
        assert!(is_wasm(" wasm32-wasip1") && !is_wasm("aarch64-apple-darwin"));
        assert!(calls_outline_atomics("aarch64-unknown-linux-gnu"));
        assert!(calls_outline_atomics("aarch64-unknown-linux-musl"));
        assert!(!calls_outline_atomics("aarch64-apple-darwin"));
        assert!(!calls_outline_atomics("x86_64-unknown-linux-gnu"));
        assert!(!calls_outline_atomics("x86_64-pc-windows-msvc"));
        assert!(!calls_outline_atomics("not a target"));
        assert!(!normalize("aarch64-apple-darwin")
            .unwrap()
            .wide_pointer_slots());
    }

    #[test]
    fn darwin_deployment_target() {
        let arg = |t: &str| normalize(t).unwrap().deployment_target_arg();
        assert_eq!(
            arg("aarch64-apple-darwin"),
            Some("-mmacosx-version-min=11.0")
        );
        assert_eq!(
            arg("x86_64-apple-darwin"),
            Some("-mmacosx-version-min=10.12")
        );
        let android = |t: &str| normalize(t).unwrap().thread_data_arg();
        assert_eq!(android("aarch64-linux-android"), Some("-fno-emulated-tls"));
        assert_eq!(android("aarch64-unknown-linux-gnu"), None);
        assert_eq!(arg("aarch64-apple-macosx14.0"), None);
        let simulator = normalize("aarch64-apple-ios-sim").unwrap();
        assert_eq!(simulator.deployment_target_arg(), None);
        assert_eq!(simulator.clang_triple(), "arm64-apple-ios17.4-simulator");
        assert!(simulator.os == Os::Darwin && simulator.has_dotprod());
        // A phone's processor is not a Mac's: what the oldest of them lacks is not used.
        let phone = normalize("aarch64-apple-ios").unwrap();
        assert_eq!(phone.clang_triple(), "arm64-apple-ios17.4");
        assert!(phone.os == Os::Darwin && !phone.has_dotprod());
        assert!(!phone.half_ops.fhm && !phone.half_ops.fp16);
        assert!(simulator.half_ops.fhm && simulator.half_ops.fp16);
        assert_eq!(arg("aarch64-unknown-linux-gnu"), None);
    }

    #[test]
    fn unsupported_triples() {
        for t in [
            "riscv64-unknown-linux-gnu",
            "x86_64-pc-windows-gnu",
            "wasm32",
            "wasm64-unknown-unknown",
            "x86_64-unknown-freebsd",
            "x86_64-apple-ios",
            "aarch64-apple-tvos",
            "x86_64-unknown-linux-ohos",
        ] {
            assert!(
                normalize(t).unwrap_err().contains("unsupported target"),
                "{t}"
            );
        }
    }
}
