//! One program version in its own `JITModule`: compiles the functions the version defines,
//! resolves everything else to code that is already loaded (trampolines, pinned code of earlier
//! versions, runtime symbols, C library functions), and registers the new code's unwind info
//! with the system (Windows x64, macOS, Linux) and its line tables with debuggers (macOS, Linux:
//! `debug_info::jit`).

use std::time::{Duration, Instant};

use cranelift_jit::{JITBuilder, JITModule};
use rustc_hash::FxHashMap;
use velt_vir::vir;

use super::notes::NoteCode;
use crate::module::{build_module_cached, DevFunction, How, Naming};

/// Address space reserved for one version's code, data and unwind records (on Windows committed until the
/// version is finished, see `jit_memory`): the first version gets the most; later ones only hold the
/// functions that changed.
const FIRST_ARENA: usize = 128 << 20;
const MIN_ARENA: usize = 4 << 20;
/// Generous bytes of unoptimized code (and data) per VIR statement, to size later arenas.
const BYTES_PER_STATEMENT: usize = 512;

/// A compiled version: by function index in the program the address of the code it defines and of
/// the trampoline it defines. Its module is dropped, which leaves the code where it is
/// (`cranelift_jit`: memory that may be running is never freed).
pub(crate) struct Version {
    /// The bytes that stay for the life of the process: code, data, and what describes them.
    pub bytes: usize,
    pub code: Vec<Option<usize>>,
    pub trampolines: Vec<Option<usize>>,
    /// The address of each of [`Inputs::wanted_statics`].
    pub statics: FxHashMap<usize, usize>,
}

/// What a version is compiled from, besides the program.
pub(crate) struct Inputs<'a> {
    /// How the version declares each function (see [`DevFunction`]).
    pub names: &'a [DevFunction],
    /// Addresses of every reference this version does not define.
    pub imports: &'a [(String, usize)],
    /// The host's symbol table.
    pub runtime: &'a [(String, usize)],
    /// The session's first version (sizes its arena).
    pub first: bool,
    /// The threads to compile on.
    pub jobs: usize,
    /// Describe the code to debuggers (`debug_info::jit`).
    pub debug_info: bool,
    /// The statics of the program this version imports under a symbol (in `imports`) instead of
    /// defining them, by index: an earlier version's module state descriptor, whose block it
    /// shares, and the tables that are the same.
    pub shared_statics: &'a FxHashMap<usize, String>,
    /// The statics this version defines whose address the session keeps, by index.
    pub wanted_statics: &'a [usize],
    /// How its code notes what an initializer reads.
    pub notes: &'a NoteCode,
}

/// Compile `program` as described by `inputs` (`used`: the externs it uses, if they are known), appending the time of each step to `timings`.
pub(crate) fn compile(
    program: &vir::Program,
    inputs: &Inputs,
    used: Option<Vec<bool>>,
    timings: &mut Vec<(&'static str, Duration)>,
) -> Result<Version, String> {
    let Inputs {
        names,
        imports,
        runtime,
        first,
        jobs,
        debug_info,
        shared_statics,
        wanted_statics,
        notes,
    } = *inputs;
    let start = Instant::now();
    // JIT code runs on this machine: its own CPU features.
    let isa = crate::isa::make_isa(&crate::host_triple(), Some("native"), false, true)?;
    let mut builder = JITBuilder::with_isa(isa.clone(), cranelift_module::default_libcall_names());
    for (name, address) in runtime.iter().chain(imports) {
        builder.symbol(name.clone(), *address as *const u8);
    }
    #[cfg(unix)]
    builder.symbol_lookup_fn(Box::new(crate::c_symbols::lookup));
    #[cfg(windows)]
    builder.symbol_lookup_fn(Box::new(crate::win_symbols::lookup));
    // std's prebuilt hook modules, where a library of them is loaded (tried first).
    builder.symbol_lookup_fn(Box::new(crate::hook_libraries::lookup));
    let known = |s: &str| runtime.iter().chain(imports).any(|(n, _)| n == s);
    if let Some(e) = crate::c_libraries::missing_c_functions(program, &known) {
        return Err(e);
    }
    builder.memory_provider(crate::jit_memory::arena(arena_size(program, names, first))?);
    let mut module = JITModule::new(builder);
    let built = build_module_cached(
        &mut module,
        &*isa,
        crate::bodies::Program::Borrowed(program),
        &Naming::Dev(names, shared_statics, notes),
        How {
            cache: None,
            kept: None,
            ready: None,
            used,
            jobs,
        },
    )?;
    #[cfg(all(windows, target_arch = "x86_64"))]
    let unwind = crate::unwind::jit_windows::JitUnwind::stage(&mut module, &built.unwind)?;
    timings.push(("compile", start.elapsed()));
    let start = Instant::now();
    module
        .finalize_definitions()
        .map_err(|e| format!("codegen: finalizing JIT code: {e}"))?;
    timings.push(("finalize", start.elapsed()));
    let start = Instant::now();
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut bytes = built.code_bytes + program.statics.iter().map(|s| s.bytes.len()).sum::<usize>();
    #[cfg(all(windows, target_arch = "x86_64"))]
    unwind.register(&module)?;
    #[cfg(unix)]
    {
        bytes += crate::unwind::jit_systemv::register(&module, &built.unwind, built.eh.as_ref())?;
    }
    timings.push(("unwind", start.elapsed()));
    #[cfg(unix)]
    if debug_info {
        let start = Instant::now();
        let addresses: Vec<u64> = (built.unit.functions.iter())
            .map(|f| module.get_finalized_function(f.id) as u64)
            .collect();
        bytes += crate::debug_info::jit::register(program, &built.unit, &addresses)?;
        timings.push(("debug info", start.elapsed()));
    }
    // Debuggers read JIT line tables on Unix only.
    #[cfg(not(unix))]
    let _ = debug_info;
    let address = |id| module.get_finalized_function(id) as usize;
    let code: Vec<Option<usize>> = built.funcs.iter().map(|id| id.map(address)).collect();
    let trampolines: Vec<Option<usize>> = names
        .iter()
        .zip(&built.references)
        .map(|(name, &id)| name.trampoline.as_ref().map(|_| address(id)))
        .collect();
    let statics = (wanted_statics.iter())
        .filter_map(|&i| Some((i, *built.statics.get(i)?)))
        .map(|(i, id)| (i, module.get_finalized_data(id).0 as usize))
        .collect();
    #[cfg(windows)]
    if let Some(&at) = code.iter().chain(&trampolines).flatten().next() {
        crate::jit_memory::give_back(at);
    }
    Ok(Version {
        bytes,
        code,
        trampolines,
        statics,
    })
}

/// Arena size for a version: everything for the first, else sized by the defined functions.
fn arena_size(program: &vir::Program, names: &[DevFunction], first: bool) -> usize {
    if first {
        return FIRST_ARENA;
    }
    let statements: usize = program
        .funcs
        .iter()
        .zip(names)
        .filter(|(_, n)| n.code.is_some())
        .map(|(f, _)| {
            f.whole()
                .blocks
                .iter()
                .map(|b| b.stmts.len() + 1)
                .sum::<usize>()
        })
        .sum();
    let data: usize = program.statics.iter().map(|s| s.bytes.len() + 16).sum();
    (statements * BYTES_PER_STATEMENT + data * 2 + names.len() * 64).clamp(MIN_ARENA, FIRST_ARENA)
}
