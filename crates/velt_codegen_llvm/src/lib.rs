//! VIR → native object file via LLVM (release backend).
//!
//! The backend prints textual LLVM IR (`.ll`) and hands it to `clang -O3 -c -x ir`, so no LLVM
//! libraries are linked into the compiler: all that is needed at build time is a `clang`
//! executable (see [`available`]). The public API mirrors `velt_codegen_cl` exactly, and so do
//! the semantics (wrapping integers, masked shifts, saturating float→int casts, NaN-aware
//! comparisons, `MIN / -1` wrapping, C ABI sign/zero extension of narrow integers).
//!
//! Modules:
//! - `target`: triple validation and per-target function attributes.
//! - `types`: VIR type → LLVM type / ABI attribute mapping, constant and symbol spelling.
//! - `module`: whole-program IR (extern declarations, functions, attribute groups).
//! - `runtime`: known runtime functions (math intrinsics, memory effects, allocator results).
//! - `strings`: inline fast paths for the hot runtime string functions (drop, `==`, `<`, one-byte
//!   slices), called instead of the runtime function.
//! - `statics`: read-only data, including relocated address slots (vtables).
//! - `function`: per-function translation (places, operands, ops, casts, terminators).
//! - `debug`: `!dbg` metadata (CodeView on Windows, DWARF elsewhere) when the VIR carries
//!   source locations (`vir::Program::files`; debug builds and `velt build -g`).
//! - `units`: splitting large programs into codegen units compiled in parallel.
//! - `inlining`: caps on how much LLVM's inliner grows a function.
//! - `clang`: running `clang` on the emitted IR.
//! - `clang_search`: choosing which `clang`.
//! - `clang_probe`: asking a candidate what it is and whether it compiles for this machine.
//! - `llc`: locating LLVM's `opt`/`llc` and running them for the WebAssembly targets.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use velt_vir::vir;

/// Early-return an `Err(String)` built with `format!`.
macro_rules! bail {
    ($($t:tt)*) => { return Err(format!($($t)*)) };
}

mod c_struct;
mod clang;
mod clang_probe;
mod clang_run;
mod clang_search;
mod clang_zig;
mod debug;
mod eh;
mod field;
mod field25519;
mod field_portable;
mod function;
mod half;
mod inlining;
mod kept;
mod llc;
mod module;
mod rounding;
mod runtime;
mod simd;
mod statics;
mod string_compare;
mod strings;
mod target;
mod tbaa;
mod tls_library;
mod types;
mod units;

#[cfg(test)]
mod tests;

pub use clang::opt_flag;
pub use clang_probe::{ask_every_clang, set_probe_memo};
pub use clang_search::{
    available, clang_version, describe_clang, find_clang, no_clang_compiles, rejected_clang,
};
pub use clang_zig::{set_installed_zig, set_pinned_llvm, InstalledZig};
pub use llc::{find_wasm_tools, set_zig, LlvmTools, ZigSource};
pub use target::{calls_outline_atomics, is_wasm};
pub use tls_library::thread_locals_object;
/// Options for [`emit_object`]: the same struct as the Cranelift backend's, so the driver can
/// pass one value to either backend.
pub use velt_codegen_cl::CodegenOptions;
use velt_codegen_cl::{CacheStats, CodeCache};

/// std's functions compiled before (`units::ready`), each under a key of everything clang was given to
/// make it.
pub trait ReadyFunctions: Sync {
    /// What [`ReadyFunctions::put`] was given for `key`, whole.
    fn get(&self, key: &[u8; 32]) -> Option<Vec<u8>>;
    /// Whether a function it lacks is made and given to it.
    fn makes(&self) -> bool {
        false
    }
    fn put(&self, _key: &[u8; 32], _value: &[u8]) -> Result<(), String> {
        Ok(())
    }
}

/// Internal result type: errors are human-readable messages.
pub(crate) type CodegenResult<T> = Result<T, String>;

/// Emit a relocatable object file (COFF / Mach-O / ELF / WebAssembly per `opts.target`) for the
/// program by compiling its LLVM IR with clang, or `opt` + `llc` for WebAssembly (`-O3` when
/// `opts.optimize`, else `-O0`).
pub fn emit_object(program: &vir::Program, opts: &CodegenOptions) -> Result<Vec<u8>, String> {
    emit_object_timed(program, opts, &mut vec![])
}

/// [`emit_object`], appending the time of its steps (`ir`: printing the module, `clang` or
/// `llc`: compiling it) to `timings` (for `velt build --timings`).
pub fn emit_object_timed(
    program: &vir::Program,
    opts: &CodegenOptions,
    timings: &mut Vec<(&'static str, Duration)>,
) -> Result<Vec<u8>, String> {
    emit_object_cached(program, opts, timings, None, false).map(|(obj, _)| obj)
}

/// [`emit_object`] for an object of std code that the std cache serves to release builds
/// (`program` imports `velt_main`; veltc `std_cache`): it declares the exceptions' personality,
/// which the unit of the program that defines `velt_main` defines where the program has pads,
/// else [`emit_personality_object`]'s object, where [`emit_object`] gives such an object a copy
/// of its own (`linkonce_odr`). Each copy a compact-unwind entry names is a personality to
/// Apple's lld, which takes three (#4905). An object for a debug build keeps its
/// copy: that program's personality is Cranelift's, for LSDAs of another form.
pub fn emit_served_object(
    program: &vir::Program,
    opts: &CodegenOptions,
) -> Result<Vec<u8>, String> {
    emit_object_cached(program, opts, &mut vec![], None, true).map(|(obj, _)| obj)
}

/// `program` as an object of which a debug link takes what the program calls: the prebuilt object
/// of std's executor and plain functions (velt_common `std_hooks/prebuilt.rs`), 500 KB of which a
/// small program needs a tenth. A linker drops code by the section, so each function and each
/// constant has one of its own, on Windows too, where other objects have none for the sake of the
/// release link (`Target::function_sections`), which never takes this one.
pub fn emit_parts_object(program: &vir::Program, opts: &CodegenOptions) -> Result<Vec<u8>, String> {
    let mut target = target::normalize(&opts.target)?.with_cpu(opts.cpu.as_deref())?;
    target.parts = true;
    emit_object_for(program, &target, true, &mut vec![], None, false).map(|(obj, _)| obj)
}

/// How the symbol of an exported function ends that other objects of a link may define too, each
/// a compile of the same function (veltc `std_cache/share.rs`): it is `linkonce_odr hidden`, and
/// the linker keeps one.
pub const SHARED: &str = "$shared";

/// `program` as an object of which a release link takes what the program calls, each constant
/// too: a prebuilt hook module's, whose tables came whole with any one of its functions
/// ([`Target::data_sections`](target::Target)).
pub fn emit_hook_object(program: &vir::Program, opts: &CodegenOptions) -> Result<Vec<u8>, String> {
    let mut target = target::normalize(&opts.target)?.with_cpu(opts.cpu.as_deref())?;
    target.data_sections = target.function_sections();
    emit_object_for(program, &target, true, &mut vec![], None, false).map(|(obj, _)| obj)
}

/// An object that defines the exceptions' personality alone, for a release build whose own code
/// has no pads but whose link takes std cache objects that name it ([`emit_served_object`]'s,
/// which declare it; veltc `std_cache::personality`). `Ok(None)` on targets without it (Windows
/// and WebAssembly).
pub fn emit_personality_object(opts: &CodegenOptions) -> Result<Option<Vec<u8>>, String> {
    let triple = target::normalize(&opts.target)?.with_cpu(opts.cpu.as_deref())?;
    let Some(ir) = eh::personality_module(&triple) else {
        return Ok(None);
    };
    clang::compile_cached(ir, &triple, true, None).map(|(obj, _)| Some(obj))
}

/// [`emit_object_timed`], taking the object from `cache` when clang compiled the same IR before;
/// `served`: [`emit_served_object`]'s.
fn emit_object_cached(
    program: &vir::Program,
    opts: &CodegenOptions,
    timings: &mut Vec<(&'static str, Duration)>,
    cache: Option<&dyn CodeCache>,
    served: bool,
) -> Result<(Vec<u8>, bool), String> {
    let triple = target::normalize(&opts.target)?.with_cpu(opts.cpu.as_deref())?;
    emit_object_for(program, &triple, opts.optimize, timings, cache, served)
}

/// [`emit_object_cached`], for `triple`.
fn emit_object_for(
    program: &vir::Program,
    triple: &target::Target,
    optimize: bool,
    timings: &mut Vec<(&'static str, Duration)>,
    cache: Option<&dyn CodeCache>,
    served: bool,
) -> Result<(Vec<u8>, bool), String> {
    let start = Instant::now();
    if let Err(errs) = velt_vir::verify(program) {
        return Err(format!("invalid VIR:\n  {}", errs.join("\n  ")));
    }
    let ir = module::emit_module_as(program, triple, optimize, served)?;
    timings.push(("ir", start.elapsed()));
    let start = Instant::now();
    let (step, obj) = if triple.is_wasm() {
        (
            "llc",
            llc::compile(&ir, triple, optimize).map(|obj| (obj, false)),
        )
    } else {
        ("clang", clang::compile_cached(ir, triple, optimize, cache))
    };
    timings.push((step, start.elapsed()));
    obj
}

/// [`emit_object_timed`] for large programs: one object per codegen unit, compiled by parallel
/// clang processes (see `units`), at most one per core. `units`: how many (`None`: from the size
/// of the program, one below 64 000 VIR statements). A WebAssembly program is one unit unless a
/// count is named, whose optimized module `llc` may take in parts, an object each (`llc::parts`).
pub fn emit_objects_timed(
    program: &vir::Program,
    opts: &CodegenOptions,
    units: Option<usize>,
    timings: &mut Vec<(&'static str, Duration)>,
) -> Result<Vec<Vec<u8>>, String> {
    emit_objects_cached(program, opts, units, timings, None).map(|(objs, _)| objs)
}

/// [`emit_objects_timed`], taking each unit's object from `cache` when clang compiled the same IR
/// with the same flags before (in any build on this machine), and storing it there otherwise; also
/// says how many units came from it.
pub fn emit_objects_cached(
    program: &vir::Program,
    opts: &CodegenOptions,
    units: Option<usize>,
    timings: &mut Vec<(&'static str, Duration)>,
    cache: Option<&dyn CodeCache>,
) -> Result<(Vec<Vec<u8>>, CacheStats), String> {
    emit_objects_from(Program::Whole(program), opts, units, timings, cache, None)
}

/// [`emit_objects_cached`] for a caller that is done with `program`: once a program of several units
/// is split, its functions are put away (`vir::Function::pack`), so that it isn't kept beside the clang
/// processes, and `give_back` is called: the time to give what they took back to the system. Of std's
/// functions, those `ready` has are linked from there (`units::ready`).
pub fn emit_objects_packing(
    program: &mut vir::Program,
    opts: &CodegenOptions,
    units: Option<usize>,
    timings: &mut Vec<(&'static str, Duration)>,
    cache: Option<&dyn CodeCache>,
    ready: Option<&dyn ReadyFunctions>,
    give_back: &dyn Fn(),
) -> Result<(Vec<Vec<u8>>, CacheStats), String> {
    let program = Program::Packing(program, give_back);
    emit_objects_from(program, opts, units, timings, cache, ready)
}

/// The program of a build.
enum Program<'a> {
    Whole(&'a vir::Program),
    /// [`emit_objects_packing`]'s.
    Packing(&'a mut vir::Program, &'a dyn Fn()),
}

impl<'a> Program<'a> {
    fn get(&self) -> &vir::Program {
        match self {
            Program::Whole(p) => p,
            Program::Packing(p, _) => p,
        }
    }

    /// The program for the units to print, with its functions put away. (By threads of their own: what
    /// those make goes into pages of theirs, not into the gaps of the ones that become free here.)
    fn pack(self) -> &'a vir::Program {
        let (program, give_back) = match self {
            Program::Whole(p) => return p,
            Program::Packing(p, give_back) => (p, give_back),
        };
        let parts: Vec<_> = (program.funcs.chunks_mut(PACK_AT_ONCE))
            .map(Mutex::new)
            .collect();
        velt_vir::parallel::map_chunks(&parts, 1, 2, velt_vir::parallel::jobs(), |_, part| {
            for part in part {
                let mut part = part.lock().unwrap_or_else(PoisonError::into_inner);
                let mut packer = vir::Packer::default();
                (part.iter().enumerate()).for_each(|(i, f)| packer.add(i, f));
                packer.finish(&mut part);
            }
        });
        drop(parts);
        give_back();
        program
    }
}

/// How many functions a thread puts away at a time.
const PACK_AT_ONCE: usize = 64;

/// [`emit_objects_cached`].
fn emit_objects_from(
    whole: Program,
    opts: &CodegenOptions,
    units: Option<usize>,
    timings: &mut Vec<(&'static str, Duration)>,
    cache: Option<&dyn CodeCache>,
    ready: Option<&dyn ReadyFunctions>,
) -> Result<(Vec<Vec<u8>>, CacheStats), String> {
    let program = whole.get();
    let mut triple = target::normalize(&opts.target)?.with_cpu(opts.cpu.as_deref())?;
    triple.library = opts.library;
    // A large program is split by content (`units::plan_groups`), into units by its size
    // (`VELT_CODEGEN_GROUPS` names another count, or `0` for the contiguous split of
    // `units::plan_apart`, for comparisons); a small one into the executor and the rest
    // (`units::plan_executor`) or not at all.
    // A WebAssembly program is one unit unless a count is named (`VELT_CODEGEN_UNITS`, or
    // `VELT_CODEGEN_GROUPS`, where `size` is the native split).
    let wasm = triple.is_wasm();
    let groups = match std::env::var("VELT_CODEGEN_GROUPS").as_deref() {
        Ok("size") => Some(units::GroupCount::BySize),
        Err(_) => (!wasm).then_some(units::GroupCount::BySize),
        Ok(n) => n
            .parse::<usize>()
            .ok()
            .filter(|&n| n > 1)
            .map(units::GroupCount::Fixed),
    }
    .filter(|_| units.is_none())
    .filter(|_| units::by_content(program));
    let count = if groups.is_some() {
        2
    } else if wasm && units.is_none() {
        1
    } else {
        units::unit_count(program, units)
    };
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    // One object for whoever asked for one unit (`--emit obj`).
    if count == 1 && wasm && opts.optimize && units.is_none() {
        let start = Instant::now();
        if let Err(errs) = velt_vir::verify(program) {
            return Err(format!("invalid VIR:\n  {}", errs.join("\n  ")));
        }
        let ir = module::emit_module_as(program, &triple, true, false)?;
        timings.push(("ir", start.elapsed()));
        let start = Instant::now();
        let objects = llc::compile_parts(ir, &triple, "", cores);
        timings.push(("opt + llc", start.elapsed()));
        return Ok((objects?, CacheStats::of(&[false])));
    }
    // (A program built for a debugger says where its code is from: no other's objects do.)
    let store = ready
        .filter(|_| program.files.is_empty())
        .filter(|_| units.is_none() && opts.optimize && !opts.library && !triple.is_wasm());
    let start = Instant::now();
    let ready = match store {
        Some(store) => {
            types::validate_aggregates(program)?;
            units::ready::plan(program, &triple, store)?
        }
        None => None,
    };
    timings.push(("ready", start.elapsed()));
    if count == 1 && ready.is_none() {
        let (obj, hit) = emit_object_cached(program, opts, timings, cache, false)?;
        return Ok((vec![obj], CacheStats::of(&[hit])));
    }
    if let Err(errs) = velt_vir::verify(program) {
        return Err(format!("invalid VIR:\n  {}", errs.join("\n  ")));
    }
    types::validate_aggregates(program)?;
    let start = Instant::now();
    let mut linked = vec![];
    let (plan, caps) = match ready {
        Some(ready) => {
            // What the objects turn out not to name, the linker drops.
            triple.data_sections = triple.function_sections();
            linked = ready.objects;
            (ready.plan, ready.caps)
        }
        None => {
            let plan = match (units, groups) {
                (_, Some(g)) => units::plan_groups(program, g),
                (Some(_), None) => units::plan(program, count),
                (None, None) if units::executor_apart(program) => units::plan_executor(program),
                (None, None) => units::plan_apart(program, count),
            };
            let caps = inlining::Caps::of_units(program, &plan.shared.funcs);
            (plan, caps)
        }
    };
    timings.push(("units", start.elapsed()));
    let start = Instant::now();
    let program = whole.pack();
    timings.push(("pack", start.elapsed()));
    let start = Instant::now();
    let numbers: Vec<usize> = (0..plan.units.len()).collect();
    let at_once = cores.div_ceil(numbers.len().max(1));
    let compile = |&number: &usize| -> Result<(Vec<Vec<u8>>, bool, Duration), String> {
        let unit = &plan.units[number];
        let ir =
            module::emit_unit_capped(program, &triple, opts.optimize, unit, &plan.shared, &caps)?;
        let start = Instant::now();
        let (objects, hit) = if wasm && opts.optimize {
            let tag = format!(".u{number}");
            (llc::compile_parts(ir, &triple, &tag, at_once)?, false)
        } else if wasm {
            (vec![llc::compile(&ir, &triple, false)?], false)
        } else {
            let (obj, hit) = clang::compile_cached(ir, &triple, opts.optimize, cache)?;
            (vec![obj], hit)
        };
        Ok((objects, hit, start.elapsed()))
    };
    let results = parallel(&numbers, cores, compile);
    let mut objects = Vec::with_capacity(results.len());
    let mut hits = Vec::with_capacity(results.len());
    let mut slowest = Duration::ZERO;
    for r in results {
        let (obj, hit, clang) = r?;
        slowest = slowest.max(clang);
        objects.extend(obj);
        hits.push(hit);
    }
    timings.push(("ir + clang (parallel)", start.elapsed()));
    timings.push(("slowest clang", slowest));
    objects.extend(linked);
    Ok((objects, CacheStats::of(&hits)))
}

/// `f` of every item, in order, on at most `threads` threads (each takes the next item left).
fn parallel<T: Sync, R: Send>(
    items: &[T],
    threads: usize,
    f: impl Fn(&T) -> Result<R, String> + Sync,
) -> Vec<Result<R, String>> {
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, Result<R, String>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads.min(items.len()))
            .map(|_| {
                scope.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(i) else {
                            return out;
                        };
                        out.push((i, f(item)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| {
                w.join().unwrap_or_else(|_| {
                    vec![(usize::MAX, Err("ICE: codegen unit thread panicked".into()))]
                })
            })
            .collect()
    });
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, r)| r).collect()
}

/// The program as textual LLVM IR for `target` (empty / `native` / `host` = the host triple) and
/// its default CPU. Needs no clang.
pub fn emit_ir(program: &vir::Program, target: &str) -> Result<String, String> {
    let triple = target::normalize(target)?;
    checked_ir(program, &triple, false)
}

/// [`emit_ir`] for `cpu` with the lane slots (`function::lanes`) on or off, to compare.
#[cfg(test)]
pub(crate) fn emit_ir_lanes(
    program: &vir::Program,
    target: &str,
    cpu: Option<&str>,
    lanes: bool,
) -> CodegenResult<String> {
    let triple = target::normalize(target)?.with_cpu(cpu)?;
    checked_ir(program, &target::Target { lanes, ..triple }, false)
}

/// The program as textual LLVM IR for `opts.target` and `opts.cpu`, as clang compiles it for an
/// object (unoptimized): what `velt build --emit llvm` prints.
pub fn emit_ir_for(program: &vir::Program, opts: &CodegenOptions) -> Result<String, String> {
    let triple = target::normalize(&opts.target)?.with_cpu(opts.cpu.as_deref())?;
    checked_ir(program, &triple, false)
}

/// The features code from this backend for `cpu` on `target` uses, as a mask over
/// `velt_codegen_cl::X86_FEATURES` on x86-64 and `ARM_FEATURES` on arm64 (`None`: the default
/// CPU), which the start-up check checks: the level's for an x86 level, the host's for
/// `native`, and for a CPU name what clang enables for it (`-march=` / `-mcpu=`), which is not
/// always what Cranelift's preset of that name does.
pub fn required_features(target: &str, cpu: Option<&str>) -> Result<u32, String> {
    match (velt_codegen_cl::level_features(target, cpu)?, cpu) {
        (Some(mask), _) => Ok(mask),
        (None, Some(cpu)) => {
            let triple = target::normalize(target)?.triple;
            match triple.starts_with("x86_64") {
                true => clang::x86_features(&triple, cpu),
                false => clang::arm_features(&triple, cpu),
            }
        }
        (None, None) => Err("ICE: the default CPU is a level".into()),
    }
}

/// Verify `program` and print its module (`optimized` only marks the debug compile unit).
fn checked_ir(
    program: &vir::Program,
    triple: &target::Target,
    optimized: bool,
) -> Result<String, String> {
    if let Err(errs) = velt_vir::verify(program) {
        return Err(format!("invalid VIR:\n  {}", errs.join("\n  ")));
    }
    module::emit_module(program, triple, optimized)
}

/// The triple of the machine the compiler runs on (same as the Cranelift backend's).
pub fn host_triple() -> String {
    velt_codegen_cl::host_triple()
}
