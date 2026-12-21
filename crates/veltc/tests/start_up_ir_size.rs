//! Every program for x86-64 and arm64 runs std's start-up check of the CPU first (rt_abi.md "CPU
//! check", std/lang/hooks/cpu.velt), so every program's code carries it. It is kept small: the
//! normal path tests the feature word and whether each variable is set, and the message and the
//! variables' parsing are out of line, with the feature names as data (std/lang/cpu/check.velt).
//! Hello world went from 133 lines of release IR to 8,795 with the check's first version; the
//! budget below keeps it from growing back unnoticed.

mod ir_lines;
mod no_window;
mod test_dir;

/// Lines of release IR for hello world, per target: 2,209 to 2,457 when the budget was set (133
/// before the start-up check, 2,267 to 2,489 on main before the writer); 9,619 to 10,668 with
/// std's writer of stdout and stderr (#2196), which every program compiles where it linked the
/// runtime's, Windows' the most with its console's UTF-16 writes. On x86-64 Linux (9,845) that
/// is std/lang/hooks/stdout_buffer.velt (2,708: appending, publishing, the end of a thread's
/// buffer and the exit's flush that waits for the lock a bounded time), out_native (1,075),
/// the check that a written string has no lone surrogate (std/lang/string/well_formed, 899),
/// stdout (771), out_posix (450: the write, and the flush of a thread std didn't start as it
/// ends), stdout_block (240) and the flush at the end of the process (180). A hello world built
/// with it runs fewer instructions than with the runtime's writer. 10,830 on Windows with the
/// exit that closes stdout to the other threads, and with the check's `getenv` declared with
/// pointers as std's other declarations of it (std/lang/cpu/check.velt). 11,025 there with the
/// writer's lock a word of its own, which threads sleep on (std/lang/hooks/stdout_lock.velt
/// `lockSlow`, 173, and `unlockSlow`, 48), where the runtime's mutex took it before. 11,513 there
/// (from 11,045; 10,442 to 10,681 on x86-64 Linux) with the process's end on Windows writing
/// stdout without waiting for a lock a thread it ended held (std/lang/hooks/stdout_shared.velt
/// `writeAtProcessEnd`, 145, and `writeEnd`, 183), the shared buffer's growth noting it moves
/// (`publish`, +187) and the Windows writes noting how far a call got (`osWrite`, +69). 11,715
/// there with a panic's end in std rather than the runtime (std/lang/hooks/panic.velt
/// `panicExit`, 152), which the report of `VELT_STDOUT_STATS` reached through the check of its
/// division by a variable; 11,511 with that report dividing by 10 only, and 11,496 since the
/// inlined stderr writers no longer tell stream 2 from 3 themselves (9,173 to 9,326 on the other
/// targets). 11,897 there (9,497 to 9,723 elsewhere) since std drops a heap string (#2196): the
/// drops of the writer and the start-up check call std/lang/hooks/str_core's `strDrop` (159
/// lines, with `dropSlice`, 86, out of line) and velt/lang/string/buffer_count's `free` (182)
/// where `velt.str_drop` (11) called the runtime. A real build links them prebuilt
/// (velt/lang/hooks/str_core), but `--emit llvm` compiles them in. 21,169 on x86-64 Linux (20,943
/// to 21,020 on arm64, 17,411 on Windows) since lowering's string builder is std's (#2196): the
/// templates of the start-up check's and the writer's messages push through str_core's builder
/// hooks (about 390 lines) and velt/lang/string/builder_push (about 1,400), whose slow path is
/// append.velt's `appendText` and `appendSlow`; on Linux and macOS the end of a panic's line
/// (std/lang/hooks/panic.velt `panicLine`) pushes a string piece, which is `strAppend` and what
/// it reaches (append.velt, about 7,200 lines, concat.velt and text_parts, about 1,700) where
/// the runtime's push of a string took one line. All of it is prebuilt in a real build. 23,947
/// on Windows (21,532 on x86-64 Linux, 21,305 to 21,382 on arm64) since std's own builder calls
/// are std's builder (#2196 S4 step 3b): the start-up check builds its message with
/// `strbufNew`, `strAppend` and `strbufFinish`, where the runtime's builder took a call each, and
/// so Windows reaches append.velt as the other targets' end of a panic's line did already.
/// Prebuilt in a real build. With a debug runtime, std's checking allocator is left out of the
/// count (`ir_lines`): about 7,900 lines on x86-64 Linux that a release runtime's build lacks.
/// 24,437 on Windows (about 530 more on every target) with the list of the threads' stdout
/// buffers, which an uncaught error on a C library's thread writes out (std/lang/hooks/
/// stdout_threads.velt: `own`, 124, `add`, 112, and `done`, 80, kept out of line so the writer's
/// slow paths call them; `std_stdout_flush_at_exit` scans the list, +118) and the buffer's slow
/// path that hands a full buffer to the list (stdout_buffer.velt `appendOwned`, out of line on
/// Linux and macOS, inlined into `appendSlow` on Windows).
/// About 24,990 on Windows since the count includes std's heap hooks (std/lang/hooks/heap.velt), which
/// every native build calls (#2196). 25,448 on Windows (from 25,068; 23,628 on x86-64 Linux, 23,398
/// to 23,562 on arm64, 380 more on every target) since a builder's push of literal ASCII copies a
/// piece of up to 16 bytes itself, in two size classes with no call (std/lang/hooks/str_core.velt
/// `strPushText`, +313), and longer ones in std/lang/string/append_write.velt `writeLong` (62).
/// Prebuilt in a real build.
const HELLO_BUDGET: usize = 25_700;

#[test]
fn hello_world_with_the_start_up_check_stays_within_its_budget() {
    let dir = test_dir::TestDir::new();
    let src = "function main() {\n  console.log(\"hi\");\n}\n";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    for target in [
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
        "aarch64-apple-darwin",
        "x86_64-pc-windows-msvc",
    ] {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args([
                "build",
                "main.velt",
                "--release",
                "--emit",
                "llvm",
                "--target",
                target,
            ])
            .current_dir(dir.path())
            .env_remove("VELT_CPU")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{target}: {err}");
        let lines = ir_lines::without_checks(&String::from_utf8_lossy(&out.stdout));
        assert!(
            lines <= HELLO_BUDGET,
            "{target}: hello world is {lines} lines of release IR, over its budget of {HELLO_BUDGET}"
        );
    }
}
