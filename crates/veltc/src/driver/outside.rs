//! Whether a program can reach the outside world (#1855 step 3): the runtime functions it can
//! call from its entry ([`velt_opt::used_externs`]) that read or change something besides the
//! program's own memory. A test harness is also the test runner (`std/test/run.velt` `runRegistered`, which
//! starts processes and reads files and the clock), so the runner is left out: what counts is
//! what the tests reach, through the functions the harness registers. `velt test` keeps a test's result only
//! for a program that reaches none: such a test passes again as long as its program is the same.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use velt_common::std_hooks::prebuilt;
use velt_opt::Follow;
use velt_vir::vir::{FuncId, Linkage, Program};

use super::std_cache::Found;
use super::{BuildError, Session};

/// C library functions std calls that touch only the program's memory or this thread's error
/// slot: allocation, the memory and string helpers, and `errno` (macOS's `__error`, glibc's
/// `__errno_location`, the CRT's `_errno`; Win32's `GetLastError` and `SetLastError`, Winsock's),
/// ntdll's translation of a status to a Win32 error, giving up the thread's turn, the raise of
/// an error a catch ends (on Windows with the filter that ends the process where none does), and the
/// end of the process (std/lang/hooks/exit.velt `endProcess`), as the runtime's exit was.
const PURE_C: &[&str] = &[
    "RtlNtStatusToDosError",
    "SwitchToThread",
    "sched_yield",
    "exit",
    "ExitProcess",
    "abort",
    "_Unwind_RaiseException",
    "RaiseException",
    "SetUnhandledExceptionFilter",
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
    "__errno",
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
pub(crate) fn reaches(program: &Program, objects: &[(&'static str, Found)]) -> String {
    let known = entries_reach(objects);
    let files = harness_files(program);
    if files == 0 {
        return describe(program, &known, &follow);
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
                true => describe(
                    program,
                    &known,
                    &|symbol: &str, through| match harness_file(symbol).is_some_and(|j| j != i) {
                        true => Follow::No,
                        false => follow(symbol, through),
                    },
                ),
            }
        })
        .collect();
    format!("files {}", each.join("|"))
}

/// How a function counts in what a program reaches: std's own work that is no input of what runs
/// not at all, the executor's through what it calls ([`is_executor`]), any other whole.
fn follow(symbol: &str, through: bool) -> Follow {
    let own = is_test_runner(symbol)
        || is_cpu_start(symbol)
        || is_output_writer(symbol)
        || is_lock_wait(symbol)
        || is_map_secret(symbol)
        || is_heap_check(symbol)
        || is_block_count(symbol);
    match own {
        true => Follow::No,
        false if is_executor(symbol) || through && serves_the_executor(symbol) => Follow::Through,
        false => Follow::Whole,
    }
}

/// The executor in Velt: when a task runs, on which thread and how a worker sleeps till then is no
/// input of what the task computes, so its system calls, the clock of its timers among them, don't
/// count. It is followed, as an instance of its generic code may be all that names a task's own, and
/// counts again from there: what it calls outside std/lang/hooks.
///
/// What a program asks it about the outside does count: a descriptor's events, a signal, and how
/// many workers the machine has.
fn is_executor(symbol: &str) -> bool {
    const ASKED: [&str; 3] = ["sched__io", "sched__signal", "sched__worker__count"];
    static MODULES: LazyLock<HashSet<String>> = LazyLock::new(|| {
        (prebuilt::private(prebuilt::EXECUTOR).iter())
            .filter_map(|m| m.strip_prefix("std/lang/hooks/"))
            .map(|m| m.replace('_', "__"))
            .collect()
    });
    // The C functions it exports: its waker tables and its threads.
    symbol.starts_with("std_sched_")
        || hooks_module(symbol)
            .is_some_and(|m| MODULES.contains(m) && !ASKED.iter().any(|a| m.starts_with(a)))
}

/// Whether std's function `symbol` does the executor's work when that calls it: the rest of
/// std/lang/hooks, the environment its switches are read from, the hand-over of its pool's results, and the
/// functions it calls Winsock by (elsewhere it calls the C library itself, `#net-calls`).
fn serves_the_executor(symbol: &str) -> bool {
    let env = (symbol.strip_prefix("_V3stdP7processP")).is_some_and(|m| {
        m.trim_start_matches(|c: char| c.is_ascii_digit())
            .starts_with("env__")
    });
    env || hooks_module(symbol).is_some()
        || symbol.starts_with("_V3stdP4syncP9hand__offN")
        || symbol.starts_with("_V3stdP3netP12calls__win32N")
}

/// The module of std/lang/hooks the item `symbol` is of, as the mangling writes it (an underscore
/// doubled); of a function declared as an object's entry too.
fn hooks_module(symbol: &str) -> Option<&str> {
    let symbol = symbol
        .strip_prefix(velt_vir::ENTRY_PREFIX)
        .unwrap_or(symbol);
    let rest = symbol.strip_prefix("_V3stdP4langP5hooksP")?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let (len, rest) = rest.split_at(digits);
    let at = len.parse().ok()?;
    rest.get(at..)?.starts_with('N').then_some(())?;
    rest.get(..at)
}

/// Whether `VELT_RC_STATS` counts the blocks a program holds (std/lang/hooks/
/// inspect_layout_keep_native.velt): `console.log` then keeps no layout for its next value.
fn is_block_count(symbol: &str) -> bool {
    hooks_module(symbol) == Some("inspect__layout__keep__native")
}

/// What starts the line of an object's manifest that says what an entry of it reaches
/// ([`entry_lines`]): `reaches:<symbol> <reasons, or ->`.
const ENTRY: &str = "reaches:";

/// What each of `entries`, functions of an object's world and the symbols programs call them by,
/// reaches: the lines of its manifest a program that links the object is told by ([`reaches`]), as it
/// has only their declarations. Asked before the object's functions are renamed or left out, so each
/// says what it would in a program that has the code itself.
pub(crate) fn entry_lines(
    program: &Program,
    entries: impl Iterator<Item = (usize, String)>,
) -> Vec<String> {
    /// A few of its reasons tell: each entry of the executor has dozens, the same ones.
    const KEPT: usize = 3;
    let none = HashMap::new();
    entries
        .map(|(at, symbol)| {
            let from = [FuncId(at as u32)];
            let mut reasons = reasons(program, from, &none, &follow);
            reasons.sort_by_key(|r| r.contains('`'));
            reasons.truncate(KEPT);
            match reasons.is_empty() {
                true => format!("{ENTRY}{symbol} -"),
                false => format!("{ENTRY}{symbol} {}", reasons.join(", ")),
            }
        })
        .collect()
}

/// What the entries of `objects` reach, as their manifests say, by symbol.
fn entries_reach<'a>(objects: &'a [(&'static str, Found)]) -> HashMap<&'a str, &'a str> {
    (objects.iter())
        .flat_map(|(_, found)| &found.entries)
        .filter_map(|line| line.strip_prefix(ENTRY)?.split_once(' '))
        .collect()
}

/// What `program` reaches from its entry, following functions as `follow` says: `-` or the reasons.
/// `known`: what the entries of the objects it links reach.
fn describe(
    program: &Program,
    known: &HashMap<&str, &str>,
    follow: &dyn Fn(&str, bool) -> Follow,
) -> String {
    let exported = (program.funcs.iter().enumerate())
        .filter(|(_, f)| f.linkage == Linkage::Export)
        .map(|(i, _)| FuncId(i as u32));
    let reasons = reasons(program, exported, known, follow);
    match reasons.is_empty() {
        true => "-".to_string(),
        false => reasons.join(", "),
    }
}

/// The reasons of [`describe`], of what the functions `from` reach.
fn reasons(
    program: &Program,
    from: impl IntoIterator<Item = FuncId>,
    known: &HashMap<&str, &str>,
    follow: &dyn Fn(&str, bool) -> Follow,
) -> Vec<String> {
    let (externs, declared) = velt_opt::used_from(program, from, follow);
    let symbols: Vec<&str> = (externs.into_iter())
        .map(|id| program.ext(id).symbol.as_str())
        .collect();
    // A call on a descriptor is covered by what produced the descriptor, when that is there.
    let others = symbols
        .iter()
        .any(|s| !DESCRIPTOR_C.contains(s) && !known.contains_key(s) && reason(s).is_some());
    let mut reasons: Vec<String> = symbols
        .iter()
        .filter(|s| !known.contains_key(**s) && !(others && DESCRIPTOR_C.contains(s)))
        .filter_map(|s| reason(s))
        .collect();
    // An object's entries: a hook is an extern of the program, a plain function of std one it
    // declares. One no manifest speaks of may reach anything.
    let declared = (declared.iter()).map(|id| program.funcs[id.0 as usize].symbol.as_str());
    for symbol in declared.chain(symbols.iter().copied().filter(|s| known.contains_key(s))) {
        match known.get(symbol) {
            Some(&"-") => {}
            Some(said) => reasons.extend(said.split(", ").map(str::to_string)),
            None => reasons.push(format!("a function of another object `{symbol}`")),
        }
    }
    reasons.sort();
    reasons.dedup();
    reasons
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
pub(crate) fn generator_reaches(program: &Program) -> String {
    // `std/generate::…` and `std/generate/<file>::…`. A host links no object.
    describe(program, &HashMap::new(), &|symbol, through| match symbol
        .starts_with("_V3stdP8generateN")
        || symbol.starts_with("_V3stdP8generateP")
    {
        true => Follow::No,
        false => follow(symbol, through),
    })
}

fn is_test_runner(symbol: &str) -> bool {
    symbol.contains("V3stdP4testP3runN13runRegistered")
}

/// std's start-up: the process's (exit.velt `processStart`, `SIGPIPE` ignored), the stamp
/// `performance.now()` counts from (clock.velt `clockStart`; who reads it reads the clock too), and the CPU check
/// (cpu.velt `cpuStart`), which asks the CPU and the OS the machine's features and reads
/// `VELT_CPU_DISABLE` and `VELT_SIMD_DISABLE`, choosing among code paths that compute the same
/// results. Facts of the machine, not input the program's output depends on: they don't count.
fn is_cpu_start(symbol: &str) -> bool {
    symbol.starts_with("_V3stdP4langP5hooksP3cpuN8cpuStart")
        || symbol.starts_with("_V3stdP4langP5hooksP4exitN12processStart")
        || symbol.starts_with("_V3stdP4langP5hooksP5clockN10clockStart")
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
    const FILES: [&str; 22] = [
        "6stdoutN",
        "11out__nativeN",
        "11out__hookedN",
        "17out__hooked__wasiN",
        "11out__atexitN",
        "10out__posixN",
        "11out__darwinN",
        "10out__linuxN",
        "10log__linesN",
        "12log__androidN",
        "8log__iosN",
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
    // The CPU's own vector and bit instructions (velt_vir::arch): each computes from its operands.
    if velt_vir::arch::ArchOp::of_symbol(symbol).is_some() {
        return None;
    }
    if rest.contains("__") {
        return Some(format!("a C function `{symbol}`"));
    }
    if PURE_OWN.iter().any(|p| symbol.starts_with(p)) {
        return None;
    }
    Some(format!("a runtime function `{symbol}`"))
}

/// In a source generator host ([`Session::generator_build`]): an error when the generators reach
/// outside the program. A generator is a pure function of its request, which makes its output
/// cacheable and running it at compile time safe (docs/internals/design/source-generators.md
/// "Running generators").
pub fn check_generator_host(sess: &mut Session, program: &Program) -> Result<(), BuildError> {
    if !sess.generator_build {
        return Ok(());
    }
    let reaches = generator_reaches(program);
    if reaches == "-" {
        return Ok(());
    }
    Err(BuildError::Failed(format!(
        "a source generator cannot reach {reaches}: it runs at compile time and gets everything \
         from its request"
    )))
}

#[cfg(test)]
mod tests;
