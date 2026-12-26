//! Whether a program can reach the outside world (#1855 step 3): the runtime functions it can
//! call from its entry ([`velt_opt::used_externs`]) that read or change something besides the
//! program's own memory. A test harness is also the test runner (`std/test/run.velt` `runRegistered`, which
//! starts processes and reads files and the clock), so the runner is left out: what counts is
//! what the tests reach, through the functions the harness registers. `velt test` keeps a test's result only
//! for a program that reaches none: such a test passes again as long as its program is the same.

use std::collections::{BTreeSet, HashMap};

use velt_vir::vir::{FuncId, Linkage, Program};

/// C library functions std calls that touch only the program's memory or this thread's error
/// slot: allocation, the memory and string helpers, and `errno` (macOS's `__error`, glibc's
/// `__errno_location`, the CRT's `_errno`; Win32's `GetLastError` and `SetLastError`, Winsock's),
/// ntdll's translation of a status to a Win32 error, giving up the thread's turn, and the end of
/// the process (std/lang/hooks/exit.velt `endProcess`), as the runtime's exit was.
const PURE_C: &[&str] = &[
    "RtlNtStatusToDosError",
    "SwitchToThread",
    "exit",
    "ExitProcess",
    "malloc",
    "calloc",
    "realloc",
    "free",
    "memcpy",
    "memmove",
    "memset",
    "memchr",
    "memcmp",
    "strlen",
    "__error",
    "__errno_location",
    "_errno",
    "GetLastError",
    "SetLastError",
    "WSAGetLastError",
    "WSASetLastError",
];

/// The C library's and Win32's calls that only the file system makes: each takes a path (std/fs/fd,
/// std/fs/whole, std/fs/tree). On Windows a spawn makes some of them too (the PATH search through `GetFileAttributesW`,
/// the NUL device through `CreateFileW`), and does touch the file system there.
const FILE_SYSTEM_C: &[&str] = &[
    "open",
    "stat",
    "lstat",
    "unlink",
    "opendir",
    "mkdir",
    "rmdir",
    "openat",
    "unlinkat",
    "CreateFileW",
    "GetFileAttributesW",
    "GetFullPathNameW",
    "FindFirstFileExW",
    "CreateDirectoryW",
];

/// Calls on a descriptor or handle, which files, sockets, pipes, the executor and threads share:
/// what produced it names what they reach, so they are left out of the reasons when anything
/// else is there. Alone (a `closeSync` of a number) each is outside as itself.
const DESCRIPTOR_C: &[&str] = &[
    "read",
    "write",
    "close",
    "pread",
    "pwrite",
    "fstat",
    "ftruncate",
    "fsync",
    "fdatasync",
    "fcntl",
    "mmap",
    "madvise",
    "fdopendir",
    "readdir",
    "closedir",
    "CloseHandle",
    "ReadFile",
    "WriteFile",
    "FindNextFileW",
    "FindClose",
    "GetFileInformationByHandle",
    "GetFileInformationByHandleEx",
    // Deleting on a handle, and opening a name relative to a directory's handle (a tree's
    // removal, std/fs/tree/win_remove.velt, whose first open is `CreateFileW`; the reactor's
    // device, std/lang/hooks/reactor_afd.velt).
    "SetFileInformationByHandle",
    "NtCreateFile",
];

/// Velt's own functions besides the runtime's that touch nothing outside: the allocator
/// (`velt_heap_*`), a module's state (`velt_module_*`), SIMD, the math and field operations, the
/// executor's (`velt_sched_*`), atomics, thread-local storage, CPU feature checks and catching a
/// Velt panic (with the underscore, and no `__`: a C library's function may be called
/// `velt_simdjson__parse` or `velt_atomic_ops__cas`).
const PURE_OWN: &[&str] = &[
    "velt_heap_",
    "velt_module_",
    "velt_simd_",
    "velt_math_",
    "velt_sched_",
    "velt_field_",
    "velt_atomic_",
    "velt_tls_",
    "velt_eh_",
];

/// What a record entry stands for when the build can't attribute code to a test file (its
/// registering function was inlined) or has no entry for it.
pub(crate) const UNKNOWN: &str = "more than the build can tell (its registration was inlined)";

/// What `program` reaches outside itself, as the build stamp records it: `-` for nothing, else a
/// message naming it (`the clock, the network`). For a test harness, one entry per test file,
/// `files <file 0>|<file 1>|…`: what each file's tests reach, from the function that registers
/// them (`harness_source`'s `__velt_r<i>`), the other files' left out. Asked before the program
/// is optimized (`super::compile_to_vir`): the functions known by their names are all there.
pub(crate) fn reaches(program: &Program) -> String {
    let files = harness_files(program);
    if files == 0 {
        return describe(program, &|symbol| {
            is_test_runner(symbol)
                || is_cpu_start(symbol)
                || is_output_writer(symbol)
                || is_lock_wait(symbol)
                || is_map_secret(symbol)
                || is_heap_check(symbol)
        });
    }
    let each: Vec<String> = (0..files)
        .map(|i| {
            let present = program
                .funcs
                .iter()
                .any(|f| harness_file(&f.symbol) == Some(i));
            match present {
                // Inlined into `main`: what it reaches is mixed with the others'.
                false => "?".to_string(),
                true => describe(program, &|symbol: &str| {
                    is_test_runner(symbol)
                        || is_cpu_start(symbol)
                        || is_output_writer(symbol)
                        || is_lock_wait(symbol)
                        || is_map_secret(symbol)
                        || is_heap_check(symbol)
                        || harness_file(symbol).is_some_and(|j| j != i)
                }),
            }
        })
        .collect();
    format!("files {}", each.join("|"))
}

/// What `program` reaches from its entry, not following what `skip` accepts: `-` or the reasons.
fn describe(program: &Program, skip: &dyn Fn(&str) -> bool) -> String {
    let symbols: Vec<&str> = velt_opt::used_externs(program, skip)
        .into_iter()
        .map(|id| program.ext(id).symbol.as_str())
        .collect();
    reasons_of(&symbols)
}

/// What calling the externs `symbols` reaches: `-` or the reasons.
fn reasons_of(symbols: &[&str]) -> String {
    // A call on a descriptor is covered by what produced the descriptor, when that is there.
    let others = symbols
        .iter()
        .any(|s| !DESCRIPTOR_C.contains(s) && reason(s).is_some());
    let mut reasons: Vec<String> = symbols
        .iter()
        .filter(|s| !(others && DESCRIPTOR_C.contains(s)))
        .filter_map(|s| reason(s))
        .collect();
    reasons.sort();
    reasons.dedup();
    match reasons.is_empty() {
        true => "-".to_string(),
        false => reasons.join(", "),
    }
}

/// How many test files a harness registers (its `__velt_r<i>` functions); 0 for other programs.
fn harness_files(program: &Program) -> usize {
    (program.funcs.iter())
        .filter_map(|f| harness_file(&f.symbol))
        .map(|i| i + 1)
        .max()
        .unwrap_or(0)
}

/// The test file whose tests the function `symbol` registers: `__velt_r<i>` of the harness, the
/// program's entry module, whose functions have no module path (`_V12____velt__r0`, underscores
/// doubled by the mangling). A function of that name in a test file or anything it imports has
/// its module in front (`_V5testsP6s_2etestN12____velt__r7`) and is that file's own code.
fn harness_file(symbol: &str) -> Option<usize> {
    let rest = symbol.strip_prefix("_V")?;
    let len_digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let len: usize = rest[..len_digits].parse().ok()?;
    let rest = &rest[len_digits..];
    let name = rest.get(..len)?;
    let index = name.strip_prefix("____velt__r")?;
    let after = &rest[len..];
    // The whole symbol: the name itself, or its poll function.
    (after.is_empty() || after.starts_with('$')).then_some(())?;
    (!index.is_empty() && index.bytes().all(|b| b.is_ascii_digit())).then_some(())?;
    index.parse().ok()
}

/// What file `index` of a stamp's `outside` record reaches (`None`: nothing): the program's
/// record for a program that is no harness, else that file's entry. A file without an entry, or
/// whose code the build couldn't attribute (`?`), reaches [`UNKNOWN`]: never nothing.
pub(crate) fn of_file(record: &str, index: usize) -> Option<String> {
    let entry = match record.strip_prefix("files ") {
        Some(files) => files.split('|').nth(index).unwrap_or("?"),
        None => record,
    };
    match entry {
        "-" => None,
        "?" | "" => Some(UNKNOWN.to_string()),
        reason => Some(reason.to_string()),
    }
}

/// Whether `symbol` is `velt/test`'s `runRegistered` (its state machine's `$poll` and `$drop` too).
/// What a source generator host reaches outside itself (docs/internals/design/source-generators.md
/// §5): `-` or the reasons. The host's own plumbing (`velt/generate`, which reads the requests
/// from standard input) is left out: what counts is what the generators it registers reach.
///
/// What std's prebuilt objects define is declared in `program` (`std_cache::prebuilt`): `known` says
/// what an entry of theirs reaches, as the object's world did ([`object_reaches`]).
pub(crate) fn generator_reaches(
    program: &Program,
    known: &HashMap<String, Vec<String>>,
) -> String {
    let index: HashMap<&str, usize> = (program.funcs.iter().enumerate())
        .filter(|(_, f)| !f.blocks.is_empty())
        .map(|(i, f)| (f.symbol.as_str(), i))
        .collect();
    let skip = |id: FuncId| not_a_generators(&program.funcs[id.0 as usize].symbol);
    let mut from: Vec<FuncId> = (program.funcs.iter().enumerate())
        .filter(|(_, f)| f.linkage == Linkage::Export)
        .map(|(i, _)| FuncId(i as u32))
        .collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut outside: BTreeSet<String> = BTreeSet::new();
    // By symbol: an entry of an object may call the program's own functions, and other objects'.
    while !from.is_empty() {
        let mut next: Vec<String> = reached(program, &from, &skip);
        from.clear();
        while let Some(symbol) = next.pop() {
            if !seen.insert(symbol.clone()) || not_a_generators(&symbol) {
                continue;
            }
            match (known.get(&symbol), index.get(symbol.as_str())) {
                (Some(more), _) => next.extend(more.iter().cloned()),
                (None, Some(&at)) => from.push(FuncId(at as u32)),
                (None, None) => {
                    outside.insert(symbol);
                }
            }
        }
    }
    let outside: Vec<&str> = outside.iter().map(String::as_str).collect();
    reasons_of(&outside)
}

/// The symbols `from` reach that `program` doesn't define: externs, and functions of other objects.
fn reached(program: &Program, from: &[FuncId], skip: &dyn Fn(FuncId) -> bool) -> Vec<String> {
    let (externs, declared) = velt_opt::reached_from(program, from, skip);
    let externs = externs.into_iter().map(|e| program.ext(e).symbol.clone());
    let declared = (declared.into_iter()).map(|f| program.funcs[f.0 as usize].symbol.clone());
    externs.chain(declared).collect()
}

/// What each function that `program`, the world of one of std's prebuilt objects, exports reaches
/// outside the object: a line `<symbol>\t<symbol> <symbol>…` for each, for a generator's host that calls
/// it ([`generator_reaches`]). `names`: the functions' own symbols, before the entries took theirs.
pub(crate) fn object_reaches(program: &Program, names: &[String]) -> Vec<String> {
    let skip = |id: FuncId| (names.get(id.0 as usize)).is_some_and(|n| not_a_generators(n));
    (program.funcs.iter().enumerate())
        .filter(|(_, f)| f.linkage == Linkage::Export && !f.blocks.is_empty())
        .map(|(i, f)| {
            let mut out = reached(program, &[FuncId(i as u32)], &skip);
            // What is known to be pure needs no word.
            out.retain(|s| reason(s).is_some() && !not_a_generators(s));
            out.sort();
            out.dedup();
            format!("{}\t{}", f.symbol, out.join(" "))
        })
        .collect()
}

/// Is the function `symbol` the host's own plumbing, or one of std's that what a generator computes
/// doesn't depend on?
fn not_a_generators(symbol: &str) -> bool {
    // `std/generate::…` and `std/generate/<file>::…`; and the C functions the executor in Velt
    // exports (`std_sched_…`: its waker tables and worker threads), live in every program that
    // loads it, which a generator's request never reaches.
    symbol.starts_with("_V3stdP8generateN")
        || symbol.starts_with("_V3stdP8generateP")
        || symbol.starts_with("std_sched_")
        || is_cpu_start(symbol)
        || is_output_writer(symbol)
        || is_lock_wait(symbol)
        || is_map_secret(symbol)
        || is_heap_check(symbol)
}

fn is_test_runner(symbol: &str) -> bool {
    symbol.contains("V3stdP4testP3runN13runRegistered")
}

/// std's start-up: the process's (exit.velt `processStart`, `SIGPIPE` ignored), and the CPU check
/// (cpu.velt `cpuStart`), which asks the CPU and the OS the machine's features and reads
/// `VELT_CPU_DISABLE` and `VELT_SIMD_DISABLE`, choosing among code paths that compute the same
/// results. Facts of the machine, not input the program's output depends on: they don't count.
fn is_cpu_start(symbol: &str) -> bool {
    symbol.starts_with("_V3stdP4langP5hooksP3cpuN8cpuStart")
        || symbol.starts_with("_V3stdP4langP5hooksP4exitN12processStart")
}

/// std's writer of standard output and standard error (std/lang/hooks/stdout.velt and the
/// files behind `#stdout-sys`, #2196): printing is not input, as the deleted runtime's writer was
/// not. What it calls besides `write` doesn't change what the program
/// computes either: whether stdout is a terminal (line flushing), `VELT_STDOUT_STATS`, waiting on
/// a full pipe or for its lock at an exit, `sched_yield` at its lock, the flushes it
/// registers for the end of the process and of a thread, the clock it times a wait by, and ending
/// the process on a closed pipe as `SIGPIPE` would. So is the wait of a thread that comes second
/// to report an uncaught error (`#uncaught-wait`): it lasts until the process ends.
fn is_output_writer(symbol: &str) -> bool {
    /// The writer's files as their symbols name them, through the `N` before the item: the
    /// mangling doubles an underscore, and the length counts it doubled.
    const FILES: [&str; 19] = [
        "6stdoutN",
        "11out__nativeN",
        "11out__hookedN",
        "17out__hooked__wasiN",
        "11out__atexitN",
        "10out__posixN",
        "11out__darwinN",
        "10out__linuxN",
        "10out__win32N",
        "16out__exit__win32N",
        "9out__wasiN",
        "15out__write__allN",
        "14stdout__bufferN",
        "19stdout__buffer__oneN",
        "14stdout__sharedN",
        "13stdout__blockN",
        "12stdout__lockN",
        "15uncaught__posixN",
        "15uncaught__win32N",
    ];
    if symbol == "std_stdout_flush_at_exit" {
        return true;
    }
    symbol
        .strip_prefix("_V3stdP4langP5hooksP")
        .is_some_and(|rest| FILES.iter().any(|f| rest.starts_with(f)))
}

/// std's checking allocator (heap_check*.velt, its fault handlers, heap.velt's start, end, exit):
/// its state and reports change nothing a generator or a test computes. Blocks are `MIMALLOC`'s.
fn is_heap_check(symbol: &str) -> bool {
    let heap = symbol.strip_prefix("_V3stdP4langP5hooksP4heapN");
    matches!(
        heap,
        Some("9heapStart" | "7heapEnd" | "8heapExit" | "8heapKept")
    ) || matches!(symbol, "std_heap_check_fault" | "std_heap_check_exception")
        || (symbol.strip_prefix("_V3stdP4langP5hooksP"))
            .map(|rest| rest.trim_start_matches(|c: char| c.is_ascii_digit()))
            .is_some_and(|name| name.starts_with("heap__check"))
}

/// A lock's waits (std/lang/hooks/mutex_slow.velt, park_table.velt and the `#word-wait` file
/// they sleep through: `WaitOnAddress`, a futex, `__ulock_wait`, and the clock its fairness
/// reads): when a thread waits for another, never what any thread computes, so they don't count.
/// A generator or a test that takes a `Mutex`
/// reaches nothing by it.
fn is_lock_wait(symbol: &str) -> bool {
    let Some(module) = symbol.strip_prefix("_V3stdP4langP5hooks") else {
        return false;
    };
    module.starts_with("P11mutex__slowN") || module.starts_with("P11park__tableN")
}

/// The drawing of the secret a map places its keys by once they pile up (std/lang/map/spread.velt): a
/// map keeps insertion order whatever its hashes, so nothing a program computes depends on it. A
/// generator or a test that uses a map reaches nothing by it.
fn is_map_secret(symbol: &str) -> bool {
    symbol.starts_with("_V3stdP4langP3mapP6spreadN10drawSecret")
}

/// The C functions std reads the clocks through (std/lang/hooks/clock_*.velt), each OS's.
const CLOCKS: [&str; 5] = [
    "clock_gettime",
    "QueryPerformanceCounter",
    "QueryPerformanceFrequency",
    "GetSystemTimePreciseAsFileTime",
    "__wasi_clock_time_get",
];

/// The C functions std draws the operating system's random numbers through (velt/crypto, UUIDs,
/// `Math.random()`'s seed: std/lang/random/os_*.velt), each OS's (`getentropy` is macOS's and
/// wasi-libc's).
const RANDOM: [&str; 3] = ["getrandom", "getentropy", "BCryptGenRandom"];

/// mimalloc's functions std's allocator hooks call, and the C library's `calloc`, which std's
/// per-thread buffers come from (the clocks'): memory, not the outside world.
const MIMALLOC: [&str; 8] = [
    "calloc",
    "mi_malloc",
    "mi_malloc_aligned",
    "mi_realloc",
    "mi_realloc_aligned",
    "mi_free",
    "mi_zalloc",
    "mi_zalloc_aligned",
];

/// What calling the extern `symbol` reaches, if anything. Only what is known to be pure is
/// inside; a C function (`open`, `CreateFileW`) and anything else unknown is outside.
fn reason(symbol: &str) -> Option<String> {
    // The allocator release builds call directly (std/lang/hooks/heap.velt): pure, as before.
    if MIMALLOC.contains(&symbol) {
        return None;
    }
    if CLOCKS.contains(&symbol) {
        return Some("the clock".into());
    }
    if RANDOM.contains(&symbol) {
        return Some("random numbers".into());
    }
    let Some(rest) = symbol.strip_prefix("velt_") else {
        if PURE_C.contains(&symbol) {
            return None;
        }
        if FILE_SYSTEM_C.contains(&symbol) {
            return Some("the file system".to_string());
        }
        return Some(format!("a C function `{symbol}`"));
    };
    // WebAssembly's instructions (velt_vir::wasm): the linear memory's size, which grows.
    if velt_vir::wasm::WasmCall::of_symbol(symbol).is_some() {
        return Some("the environment".into());
    }
    if rest.contains("__") {
        return Some(format!("a C function `{symbol}`"));
    }
    if PURE_OWN.iter().any(|p| symbol.starts_with(p)) {
        return None;
    }
    Some(format!("a runtime function `{symbol}`"))
}

#[cfg(test)]
mod tests {
    use super::{harness_file, of_file, reaches, reason, UNKNOWN};
    use velt_vir::vir::{
        BasicBlock, BlockId, Callee, Const, ExternFn, ExternId, FuncId, Function, Linkage, Operand,
        Program, Terminator, Ty,
    };

    /// A function `symbol` that calls `callees` in turn.
    fn func(symbol: &str, linkage: Linkage, callees: &[Callee]) -> Function {
        let mut blocks: Vec<BasicBlock> = callees
            .iter()
            .enumerate()
            .map(|(i, callee)| BasicBlock {
                stmts: vec![],
                term: Terminator::Call {
                    callee: callee.clone(),
                    args: vec![],
                    dest: None,
                    next: BlockId(i as u32 + 1),
                    unwind: None,
                },
            })
            .collect();
        blocks.push(BasicBlock {
            stmts: vec![],
            term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
        });
        Function {
            symbol: symbol.into(),
            params: vec![],
            ret: Ty::Unit,
            locals: vec![],
            blocks,
            linkage,
            locs: vec![],
            param_attrs: vec![],
            is_poll: false,
            target: velt_vir::simd::ExtSet::NONE,
            baseline: false,
            cold: false,
            rare: false,
            inline: velt_vir::vir::Inline::Default,
            inline_calls: vec![],
            stops_unwind: false,
            called_by_name: false,
            c_abi: None,
        }
    }

    /// A harness of three files whose registering function for file 1 was inlined into `main`:
    /// file 0 reads the clock, file 2 nothing, and file 1's code (the file system) sits in `main`.
    #[test]
    fn a_file_whose_registration_was_inlined_is_never_pure() {
        let ext = |symbol: &str| ExternFn {
            symbol: symbol.into(),
            params: vec![],
            ret: Ty::Unit,
            noreturn: false,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        };
        let r0 = func(
            "_V12____velt__r0",
            Linkage::Internal,
            &[Callee::Extern(ExternId(0))],
        );
        let r2 = func("_V12____velt__r2", Linkage::Internal, &[]);
        let main = func(
            "velt_main",
            Linkage::Export,
            &[
                Callee::Func(FuncId(0)),
                Callee::Extern(ExternId(1)),
                Callee::Func(FuncId(1)),
            ],
        );
        let program = Program {
            aggs: vec![],
            funcs: vec![r0, r2, main],
            externs: vec![ext("clock_gettime"), ext("open")],
            statics: vec![],
            files: vec![],
            debug_types: vec![],
        };
        let record = reaches(&program);
        // `main`'s own code counts for every file, the inlined file 1 is unknown.
        assert_eq!(record, "files the clock, the file system|?|the file system");
        assert_eq!(of_file(&record, 1).as_deref(), Some(UNKNOWN));
        // A fourth file the record has no entry for is unknown too, never pure.
        assert_eq!(of_file(&record, 3).as_deref(), Some(UNKNOWN));
    }

    /// Every native program starts with std's start-up: `SIGPIPE` ignored (`signal`), and on
    /// x86-64 and arm64 the CPU check, which asks the OS for the CPU's features and reads two
    /// variables (`getenv`, and on arm64 `getauxval` or `sysctlbyname`): no input, so hello world
    /// still reaches nothing, for `velt test`'s results and for a source generator.
    #[test]
    fn the_start_up_check_of_the_cpu_is_no_input() {
        for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
            let opts = crate::driver::BuildOptions {
                input: "main.velt".into(),
                root_source: Some("function main() {\n  console.log(\"hi\");\n}\n".into()),
                target: Some(target.into()),
                ..Default::default()
            };
            let mut sess = crate::driver::Session::new();
            let program = crate::driver::compile(&mut sess, &opts)
                .unwrap_or_else(|_| panic!("{}", sess.render_diagnostics()));
            // The CPU check reads its variables; the process's start ignores `SIGPIPE`.
            let reached = |s: &str| program.externs.iter().any(|e| e.symbol == s);
            assert!(reached("getenv") && reached("signal"), "{target}");
            assert_eq!(reaches(&program), "-", "{target}");
            assert_eq!(super::generator_reaches(&program), "-", "{target}");
        }
    }

    /// A `Mutex`'s slow path sleeps through each OS's C functions (`__ulock_wait` and
    /// `clock_gettime_nsec_np`, `WaitOnAddress` and `clock`): a program that takes one reaches
    /// nothing by it, for `velt test`'s results and for a source generator, as with the runtime's
    /// mutex before.
    #[test]
    fn a_lock_is_no_input() {
        let source = "function main() {\n  const m = shared(new Mutex<number>(0));\n  \
                      console.log(m.with((v) => v + 1));\n}\n";
        for target in ["aarch64-apple-darwin", "x86_64-pc-windows-msvc"] {
            let opts = crate::driver::BuildOptions {
                input: "main.velt".into(),
                root_source: Some(source.into()),
                target: Some(target.into()),
                ..Default::default()
            };
            let mut sess = crate::driver::Session::new();
            let program = crate::driver::compile(&mut sess, &opts)
                .unwrap_or_else(|_| panic!("{}", sess.render_diagnostics()));
            assert!(
                (program.funcs.iter()).any(|f| f.symbol.contains("P11park__tableN")),
                "{target}: the lock can park"
            );
            assert_eq!(reaches(&program), "-", "{target}");
            assert_eq!(super::generator_reaches(&program), "-", "{target}");
        }
    }

    /// What a program whose `main` calls the C functions `symbols` reaches.
    fn reaching(symbols: &[&str]) -> String {
        let ext = |symbol: &str| ExternFn {
            symbol: symbol.into(),
            params: vec![],
            ret: Ty::Unit,
            noreturn: false,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        };
        let calls: Vec<Callee> = (0..symbols.len())
            .map(|i| Callee::Extern(ExternId(i as u32)))
            .collect();
        let program = Program {
            aggs: vec![],
            funcs: vec![func("velt_main", Linkage::Export, &calls)],
            externs: symbols.iter().map(|s| ext(s)).collect(),
            statics: vec![],
            files: vec![],
            debug_types: vec![],
        };
        reaches(&program)
    }

    /// A map may draw a secret (std/lang/map/spread.velt), which nothing a program computes shows.
    #[test]
    fn the_secret_of_a_map_is_no_input() {
        let program = |value: &str, target: &str| {
            let source = format!(
                "function main() {{\n  const m = new Map<string, number>();\n  \
                 m.set(`k${{m.size}}`, {value});\n  console.log(m.get(\"k0\"));\n}}\n"
            );
            let opts = crate::driver::BuildOptions {
                input: "main.velt".into(),
                root_source: Some(source),
                target: Some(target.into()),
                ..Default::default()
            };
            let mut sess = crate::driver::Session::new();
            crate::driver::compile(&mut sess, &opts)
                .unwrap_or_else(|_| panic!("{}", sess.render_diagnostics()))
        };
        for target in [
            "aarch64-apple-darwin",
            "x86_64-pc-windows-msvc",
            "x86_64-unknown-linux-gnu",
        ] {
            let plain = program("1", target);
            assert!(
                (plain.funcs.iter()).any(|f| super::is_map_secret(&f.symbol)),
                "{target}: the program can draw the secret"
            );
            assert_eq!(reaches(&plain), "-", "{target}");
            assert_eq!(super::generator_reaches(&plain), "-", "{target}");
            // Random numbers the program asks for count beside it.
            let random = program("Math.random()", target);
            assert!(reaches(&random).contains("random numbers"), "{target}");
        }
    }

    /// Calls on a descriptor are covered by what produced it: a program that only uses sockets or
    /// child processes doesn't reach the file system, one that opens a file does, and a lone
    /// `close` of a number is outside as itself.
    #[test]
    fn a_descriptor_is_named_by_what_produced_it() {
        let network = reaching(&[
            "socket", "connect", "read", "write", "close", "fcntl", "__error",
        ]);
        assert!(!network.contains("the file system"), "{network}");
        assert!(network.contains("a C function `connect`"), "{network}");
        let spawn = reaching(&["posix_spawn", "pipe", "read", "close", "waitpid"]);
        assert!(!spawn.contains("the file system"), "{spawn}");
        assert!(!spawn.contains("`read`"), "{spawn}");
        let windows = reaching(&["CreatePipe", "ReadFile", "CloseHandle", "GetLastError"]);
        assert_eq!(windows, "a C function `CreatePipe`");
        let file = reaching(&["open", "fstat", "read", "close", "malloc", "__error"]);
        assert_eq!(file, "the file system");
        // Windows' removal of a tree: its opens relative to a handle and its deletes on one are
        // named by the `CreateFileW` that opened the root.
        let tree = reaching(&[
            "CreateFileW",
            "NtCreateFile",
            "GetFileInformationByHandleEx",
            "SetFileInformationByHandle",
            "RtlNtStatusToDosError",
            "SwitchToThread",
            "CloseHandle",
            "GetLastError",
        ]);
        assert_eq!(tree, "the file system");
        assert_eq!(
            reaching(&["NtCreateFile", "CloseHandle"]),
            "a C function `CloseHandle`, a C function `NtCreateFile`"
        );
        assert_eq!(reaching(&["close", "__error"]), "a C function `close`");
        let pure = reaching(&["malloc", "memcpy", "free", "exit", "ExitProcess"]);
        assert_eq!(pure, "-");
    }

    #[test]
    fn harness_files_are_found_by_their_registering_function() {
        assert_eq!(harness_file("_V12____velt__r0"), Some(0));
        assert_eq!(harness_file("_V13____velt__r12$poll"), Some(12));
        assert_eq!(harness_file("_V13____velt__r1x"), None);
        assert_eq!(harness_file("_V12____velt__r0_T3i64"), None);
        // A user's function of the same name, in a test file's module, is that file's code.
        assert_eq!(harness_file("_V5testsP6s_2etestN12____velt__r7"), None);
        assert_eq!(harness_file("_V5testsN12____velt__r7"), None);
        assert_eq!(
            of_file("files -|the clock", 1).as_deref(),
            Some("the clock")
        );
        assert_eq!(of_file("files -|the clock", 0), None);
        assert_eq!(of_file("the network", 3).as_deref(), Some("the network"));
        assert_eq!(of_file("-", 0), None);
        // A file the record has no entry for, or whose code was inlined, is never pure.
        assert_eq!(of_file("files the clock", 1).as_deref(), Some(UNKNOWN));
        assert_eq!(of_file("files ?|-", 0).as_deref(), Some(UNKNOWN));
    }

    #[test]
    fn only_what_is_known_to_be_pure_is_inside() {
        let outside = |s: &str| reason(s).unwrap_or_else(|| panic!("{s} counted as inside"));
        assert_eq!(outside("clock_gettime"), "the clock");
        assert_eq!(outside("QueryPerformanceCounter"), "the clock");
        assert_eq!(outside("getrandom"), "random numbers");
        assert_eq!(outside("getentropy"), "random numbers");
        assert_eq!(outside("BCryptGenRandom"), "random numbers");
        assert_eq!(outside("velt_wasm_memory_size"), "the environment");
        assert_eq!(outside("isatty"), "a C function `isatty`");
        // C functions (also named like Velt's own prefixes), runtime functions not listed pure.
        assert_eq!(outside("open"), "the file system");
        assert_eq!(outside("CreateFileW"), "the file system");
        assert_eq!(outside("opendir"), "the file system");
        assert_eq!(outside("unlinkat"), "the file system");
        assert_eq!(outside("FindFirstFileExW"), "the file system");
        assert_eq!(outside("gethostname"), "a C function `gethostname`");
        assert_eq!(outside("read"), "a C function `read`");
        assert_eq!(
            outside("velt_simdjson__parse"),
            "a C function `velt_simdjson__parse`"
        );
        assert_eq!(
            outside("velt_atomic_ops__cas"),
            "a C function `velt_atomic_ops__cas`"
        );
        // A `velt_` name not known to be pure is outside, whatever follows the prefix (the
        // deleted runtime's old names included), and a package's export is a C function.
        for unknown in ["velt_fs_open_read", "velt_newthing_x", "velt_rt_spawn"] {
            assert_eq!(outside(unknown), format!("a runtime function `{unknown}`"));
        }
        assert_eq!(outside("velt_rt__open"), "a C function `velt_rt__open`");
        assert_eq!(
            outside("velt_std_sqlite_open"),
            "a runtime function `velt_std_sqlite_open`"
        );
        for inside in [
            "velt_sched_timer_new",
            "velt_heap_alloc",
            "velt_heap_realloc",
            "velt_heap_free",
            "velt_module_state",
            "velt_module_block",
            "mi_malloc",
            "mi_free",
            "velt_sched_uncaught_now",
            "velt_atomic_load_u64",
            "velt_simd_add_f32x4",
            "velt_math_umulh",
            "velt_field_p256_mul",
            "velt_field_x25519_ladder",
            "malloc",
            "memcpy",
            "__error",
            "GetLastError",
        ] {
            assert_eq!(reason(inside), None, "{inside}");
        }
    }

    /// The writer's files by their mangled names: each file's items are the writer's, a file
    /// whose name only starts like one of them (`stdout_x`) or another module's item is not.
    #[test]
    fn the_writer_s_items_are_those_of_its_files() {
        for file in [
            "stdout",
            "out_native",
            "out_hooked",
            "out_hooked_wasi",
            "out_atexit",
            "out_posix",
            "out_darwin",
            "out_linux",
            "out_win32",
            "out_exit_win32",
            "out_wasi",
            "out_write_all",
            "stdout_buffer",
            "stdout_buffer_one",
            "stdout_shared",
            "stdout_block",
            "stdout_lock",
            "uncaught_posix",
            "uncaught_win32",
        ] {
            let name = file.replace('_', "__");
            let symbol = format!("_V3stdP4langP5hooksP{}{name}N5flush", name.len());
            assert!(super::is_output_writer(&symbol), "{symbol}");
        }
        assert!(super::is_output_writer("std_stdout_flush_at_exit"));
        for other in [
            "_V3stdP4langP5hooksP9stdout__xN5flush",
            "_V3stdP4langP5hooksP5sched5flush",
            "_V3stdP4langP5hooksP5schedN5flush",
            "_V3stdP2fsP6stdoutN5flush",
        ] {
            assert!(!super::is_output_writer(other), "{other}");
        }
    }
}
