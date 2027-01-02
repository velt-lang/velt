//! Which programs reach the outside world, and what they are said to reach.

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
        keeps_registers: false,
        inline: velt_vir::vir::Inline::Default,
        inline_calls: vec![],
        stops_unwind: false,
        called_by_name: false,
        c_abi: None,
        packed: Default::default(),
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
    let record = reaches(&program, &[]);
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
        assert_eq!(reaches(&program, &[]), "-", "{target}");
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
        assert_eq!(reaches(&program, &[]), "-", "{target}");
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
    reaches(&program, &[])
}

fn compiled(source: String, target: &str) -> Program {
    let opts = crate::driver::BuildOptions {
        input: "main.velt".into(),
        root_source: Some(source),
        target: Some(target.into()),
        ..Default::default()
    };
    let mut sess = crate::driver::Session::new();
    crate::driver::compile(&mut sess, &opts)
        .unwrap_or_else(|_| panic!("{}", sess.render_diagnostics()))
}

/// A map may draw a secret (std/lang/map/spread.velt), which nothing a program computes shows.
#[test]
fn the_secret_of_a_map_is_no_input() {
    let program = |value: &str, target: &str| {
        let source = format!(
            "function main() {{\n  const m = new Map<string, number>();\n  \
                 m.set(`k${{m.size}}`, {value});\n  console.log(m.get(\"k0\"));\n}}\n"
        );
        compiled(source, target)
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
        assert_eq!(reaches(&plain, &[]), "-", "{target}");
        assert_eq!(super::generator_reaches(&plain), "-", "{target}");
        // Random numbers the program asks for count beside it.
        let random = program("Math.random()", target);
        assert!(reaches(&random, &[]).contains("random numbers"), "{target}");
    }
}

/// So may a deep comparison (std/lang/equal).
#[test]
fn the_secret_of_a_comparison_is_no_input() {
    let source = r#"import { expect } from "velt/test";
function main() {
  expect({ x: 1 } as unknown).toEqual({ x: 1 } as unknown);
  expect(new Set<unknown>([1]) as unknown).toEqual(new Set<unknown>([1]) as unknown);
}
"#;
    let program = compiled(source.into(), "x86_64-unknown-linux-gnu");
    let by = |part: &str| program.funcs.iter().any(|f| f.symbol.contains(part));
    assert!(
        by("equalByName") && by("equalCollections"),
        "it compares an `unknown`"
    );
    let found = super::generator_reaches(&program);
    assert!(!found.contains("random numbers"), "{found}");
}

/// What tests do that reach nothing outside is no input on any OS: an `expect` that may throw and a
/// `catch` (each OS's unwinder), a promise, a timer, std's texts and maps, a printed value.
#[test]
fn what_a_pure_test_does_is_no_input() {
    let source = r#"import { expect } from "velt/test";
async function later(n: number): Promise<number> {
  await new Promise<void>((done) => { setTimeout(() => done(), 1); });
  return n;
}
function fails(n: number): number {
  if (n > 1) throw new Error("no " + n);
  return n;
}
async function main() {
  expect(1 + 1).toBe(2);
  expect([1, 2]).toEqual([1, 2]);
  expect(() => fails(2)).toThrow("no");
  try { fails(3); } catch (e) { console.log((e as Error).message); }
  const m = new Map<string, number>();
  m.set("a-b".replace("-", "+").toUpperCase(), 1);
  expect([...m.keys()].join("|").padStart(4, ".")).toBe(".A+B");
  expect((1.256).toFixed(2)).toBe("1.26");
  expect(/a(\d+)/.exec("xa12")![1]).toBe("12");
  const r = await Promise.all([later(2), Promise.resolve(3)]);
  expect(r[1]).toBe(3);
  console.log("x", [1, 2.5], { a: 1 });
}
"#;
    let found: Vec<String> = [
        "x86_64-unknown-linux-gnu",
        "aarch64-apple-darwin",
        "x86_64-pc-windows-msvc",
    ]
    .iter()
    .map(|target| reaches(&compiled(source.into(), target), &[]))
    .collect();
    assert_eq!(found, ["-", "-", "-"]);
}

/// The executor calls Winsock by functions of velt/net's (`what_a_pure_test_does_is_no_input`); what a
/// program's own sockets call by them counts.
#[test]
fn a_program_s_own_sockets_are_outside() {
    let source = r#"import { connect } from "velt/net";
async function main() {
  const c = await connect("127.0.0.1:9");
  await c.write("x");
}
"#;
    for target in ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"] {
        let found = reaches(&compiled(source.into(), target), &[]);
        let calls = ["connect", "send"].map(|f| found.contains(&format!("`{f}`")));
        assert_eq!(calls, [true; 2], "{target}: {found}");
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
    for i in 0..velt_vir::arch::ROWS.len() {
        let symbol = velt_vir::arch::ArchOp(i as u16).symbol();
        assert_eq!(reason(&symbol), None, "{symbol}");
    }
    assert_eq!(
        outside("velt_arch_avx2_x"),
        "a runtime function `velt_arch_avx2_x`"
    );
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
        "log_lines",
        "log_android",
        "log_ios",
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

/// The executor's calls don't count, and the code of a task does, also where an instance of the
/// executor's generic code is all that names it. What a program asks the reactor itself does.
#[test]
fn the_executor_is_walked_through() {
    const SPAWN: &str = "_V3stdP4langP5hooksP12sched__spawnN5spawn_T4task";
    const HELPER: &str = "_V3stdP4langP5hooksP14reactor__epollN4wait";
    const SOURCE: &str = "_V3stdP4langP5hooksP9sched__ioN8register";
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
    let reaching = |main: u32, task: &[Callee]| {
        let program = Program {
            aggs: vec![],
            funcs: vec![
                func("velt_main", Linkage::Export, &[Callee::Func(FuncId(main))]),
                func(
                    SPAWN,
                    Linkage::Internal,
                    &[
                        Callee::Extern(ExternId(0)),
                        Callee::Func(FuncId(2)),
                        Callee::Func(FuncId(3)),
                        Callee::Func(FuncId(4)),
                    ],
                ),
                func(HELPER, Linkage::Internal, &[Callee::Extern(ExternId(1))]),
                func("_V4taskN4task$poll", Linkage::Internal, task),
                func(SOURCE, Linkage::Internal, &[Callee::Extern(ExternId(1))]),
            ],
            externs: vec![ext("pthread_create"), ext("epoll_wait"), ext("open")],
            statics: vec![],
            files: vec![],
            debug_types: vec![],
        };
        reaches(&program, &[])
    };
    assert_eq!(reaching(1, &[]), "-");
    assert_eq!(
        reaching(1, &[Callee::Extern(ExternId(2))]),
        "the file system"
    );
    // The task itself calls what the executor calls too.
    assert_eq!(
        reaching(1, &[Callee::Func(FuncId(2))]),
        "a C function `epoll_wait`"
    );
    assert_eq!(reaching(4, &[]), "a C function `epoll_wait`");
}

/// A program knows an entry of an object by what its manifest says of it; one it says nothing of
/// may reach anything.
#[test]
fn an_object_s_entry_reaches_what_its_manifest_says() {
    const CLOCK: &str = "velt_obj__V3stdP4timeN3now";
    let program = Program {
        aggs: vec![],
        funcs: vec![
            func(
                "velt_main",
                Linkage::Export,
                &[Callee::Extern(ExternId(0)), Callee::Func(FuncId(1))],
            ),
            func(CLOCK, Linkage::Import, &[]),
        ],
        externs: vec![ExternFn {
            symbol: "velt_hook_string_trim".into(),
            params: vec![],
            ret: Ty::Unit,
            noreturn: false,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        }],
        statics: vec![],
        files: vec![],
        debug_types: vec![],
    };
    let said = |lines: &[&str]| {
        let found = crate::driver::std_cache::Found {
            object: Default::default(),
            entries: lines.iter().map(|l| l.to_string()).collect(),
            files: vec![],
            tls: vec![],
            statics: vec![],
            held: vec![],
            shipped: false,
            _pinned: None,
        };
        reaches(&program, &[("lang_string_trim", found)])
    };
    assert_eq!(
        said(&[
            "reaches:velt_hook_string_trim -",
            &format!("reaches:{CLOCK} -")
        ]),
        "-"
    );
    assert_eq!(
        said(&[
            "reaches:velt_hook_string_trim -",
            &format!("reaches:{CLOCK} the clock, a C function `f`")
        ]),
        "a C function `f`, the clock"
    );
    assert_eq!(
        said(&[]),
        format!(
            "a function of another object `{CLOCK}`, a runtime function `velt_hook_string_trim`"
        )
    );
}
