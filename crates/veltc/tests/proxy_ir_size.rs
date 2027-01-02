//! A program pays for what it can call through `any` (#2424). `new Proxy` loads velt/lang/proxy,
//! whose `AnyCall` slot can reach every generic array algorithm on a proxy; those are compiled only
//! when the program can call one (`anyMethodCalled`), `Reflect.get`'s answer to a class getter read
//! on a brand only when such a read exists (`stdUsed`), and a member of any class only when its name
//! is called (`Cx::any_called`). One `new Proxy` took a program from 59 to 318,901 lines of release
//! IR before; the budget below keeps the IR from growing back unnoticed.
//!
//! The budgets are set from the counts this test gets as CI runs it (`cargo test`, a debug
//! `velt`), the higher of Linux and Windows, plus headroom. A release `velt` counts more: it
//! compiles std for the release runtime it is installed beside (the heap hooks, about 1,900
//! lines on Linux), so `cargo test --release` is not the reference.

mod ir_lines;
mod no_window;
mod test_dir;

/// The release LLVM IR of `src`, compiled as `main.velt`.
fn release_ir(src: &str) -> String {
    ir_of(src, &["--release"])
}

/// The LLVM IR of `src`, compiled as `main.velt` with `flags`.
fn ir_of(src: &str, flags: &[&str]) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "llvm"])
        .args(flags)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A read through a proxy, printed as the number it is: printing the `any` itself would bring
/// `console.log`'s line breaking, which is the price of printing a dynamic value, not of a
/// `Proxy` ([`PRINTS_ANY`] measures that).
const READ: &str = "const p = new Proxy({ a: 1 } as any, {});\nconsole.log(p.a as number);\n";

/// Lines of release IR for `READ`: 37,557 when the budget was set, 47,165 since std prints
/// numbers (#3154). A proxy's key text needs a float's text (`p[1.5]` reads the key `"1.5"`),
/// and std's shortest printer, about 5,200 lines, is that now. A real build links it prebuilt
/// (velt/lang/hooks/number_shortest, from the build cache or the toolchain), but `--emit llvm`
/// compiles it in. 57,117 since `charAt` and `slice` of non-ASCII text are std's (#2816):
/// `Reflect.get`'s element read of an `any` target may index a string, and the position
/// translation (velt/lang/string/positions, about 5,100 lines) is prebuilt the same way. 59,857
/// since a proxy of a function is callable (#3978): the proxy's apply slot, its `call` / `apply`
/// / `bind` keys and the walk to the `apply` trap or the target (velt/lang/proxy/calls, about
/// 3,100 lines), which a program with a proxy can reach whenever it calls a value held as `any`
/// (the proxy's own member calls do). About 2,100 more since a string's byte slice is std's
/// (#2196): the same string reads of `Reflect.get` (and `cutWide` of velt/lang/string/positions)
/// cut their piece with velt/lang/string/byte_slice's `byteSlice` (about 1,600 lines), which
/// counts the piece's units with unit_count's `countUnits` (about 360) and the SIMD helpers both
/// use (about 130), where a runtime call took one line. About 9,000 more on Windows since std
/// writes stdout and stderr (#2196): the writer moved from the runtime into the program
/// (std/lang/hooks/out_native, stdout_buffer, stdout_block and the OS's file, out_win32 there,
/// about 9,200 lines there and fewer elsewhere), and a number's text goes to it inlined. About
/// 450 more since the end of a panic is std's (#2196): a member read of `undefined` or `null`
/// through `any` (`Reflect.get` has 16) can panic, which reaches std/lang/hooks/panic's
/// `panicExit` (about 150) and `panicKeyText` (about 350, the key without a symbol's U+FFFF),
/// where a runtime call took one line. About 40 more since `panicKeyText` returns a copy of the
/// key's text, not a view of it: a short key's bytes are inline in its parameter, gone after the
/// call (goldens `lang/any_index_null_error`, `any_fraction_key_null`): 71,835 on Windows then.
/// Fewer since an `any` table's format entry is made only where something formats a dynamic
/// value (velt_vir `glue/demand.rs`): the program formats none, so it has no format glue for what
/// its `any` values hold.
/// About 450 more (72,289 on Windows) since std copies and drops a heap string (#2196):
/// lowering calls std/lang/hooks/str_core's `strClone` (73 lines) and `strDrop` (159, with
/// `dropSlice`, 86, out of line) and velt/lang/string/buffer_count's `free` (182) where
/// `velt.str_drop` (11) called the runtime. They are separate functions already; a real build
/// links them prebuilt (velt/lang/hooks/str_core), but `--emit llvm` compiles them in. About
/// 2,950 more (75,244 on Windows) since a string's `a + b` is std's (#2196): the messages of
/// `Reflect.get`, the traps and an index out of bounds call str_core's `strConcat` (about 1,700
/// lines, concat.velt's work inlined into it), which builds its result with text_parts'
/// `joinedText` (620) and `loneOf` (530). Its one cold path, the join of a surrogate pair across
/// the two pieces, out of line is no fewer lines (+93 in all), and these are prebuilt in a real
/// build as above. About 10,800 more (86,215 on Windows, 82,218 on Linux) since lowering's
/// string builder is std's (#2196): the templates of the messages push through str_core's
/// builder hooks and velt/lang/string/builder_push, and a string piece through `strAppend`
/// (append.velt, about 7,200 lines), where the runtime's builder took one line a push; prebuilt
/// in a real build. About 1,400 more since a string that owns its bytes is std's (#2196):
/// velt/lang/string/owned's `ownedText` (1,108 lines) copies a borrowed string through the
/// builder and builder_push's `pushCounted` (320), where the runtime's copy took one line:
/// 87,678 on Windows, 82,939 on Linux. A real need can raise the budget; a new dependency of `Proxy` on
/// the array algorithms or on `sort` can't get past it, nor can the executor (about 180,000
/// lines), which a program that runs no task never reaches.
/// About 1,800 more since the table of live views is std's (#2196): std/lang/hooks/views'
/// `viewPut` and `viewRemove`, which the runtime held before (73,214 on Windows then, 69,925 on
/// Linux): 84,284 on Linux with all of the above (Windows counts about 4,700 more). 88,958 on
/// Windows and 84,227 on Linux when the string builder moved to std; the budget leaves room for
/// about 1,700 more lines of the proxy's own work.
/// About 1,060 more since a target that is no object is Node's `TypeError` (#4728): the
/// constructor, inlined at each `new Proxy` (the program's and `arrayMethodApply`'s), asks
/// `typeof target` for `"object"` and `"function"`, and `typeof` of an `any` builds its text and,
/// for an object, asks a proxy whether it is a function: about 525 lines at each. One `typeof` in
/// a function of its own saves 134 of them, and testing for the primitives instead costs more.
/// 90,729 on Windows and 87,126 on Linux before, 91,788 and 88,185 with it.
/// About 530 more since the start-up CPU check's work is a prebuilt hook module
/// (std/lang/hooks/cpu_found.velt, compiled in by `--emit llvm` like the others): its error is
/// written as bytes, not through std's string core, which a build links compiled for `--cpu`
/// (std/lang/cpu/check.velt `missingBytes` 671 lines, `putNames` 382, `putText` 197, out of line;
/// inlined, `putText` made `missingBytes` 1,183 lines), and `cpu_found`'s `cpuRefuse` (217):
/// 94,005 on Windows with `putText` inlined, 93,155 out of line.
/// About 650 more since copies of an `any` holding a symbol or `boolean | undefined` share one
/// counted box: the box glue of `symbol`, `Option<bool>` and `OptionU<bool>` (transfer, drop,
/// clone, share) tests and steps the count, about 300 lines, and `Reflect.get`, which boxes such
/// values into its answer, sets the count of each box it makes (about 200); the traps' `proxyGet`
/// and the proxy's array reads take the rest. 92,942 on Windows before, 93,598 with it; 94,359
/// with it and the CPU check's module above.
/// About 3,800 more since an accessor reached through `Reflect` runs with its receiver: a key is
/// made plain by keys.velt's `plainKey` (1,697 lines), a view without traps reads its object by
/// view.velt's `viewGet` (822), and an array's methods take the rest (92,290 on Windows before,
/// 96,090 with it). `Reflect.get` asks a proxy at one place: at two, the traps' read is compiled
/// twice (2,700 lines, 98,468 in all).
/// About 8,900 more since an error is one type for every function (#7066): `p.a as number` may throw
/// out of `main`, which reports it as Node does (std's `uncaughtHeader`, about 1,100), and an error
/// is held as `any`, whose tables for std's eleven error classes are some 5,000 lines. 104,913 on
/// Linux (Windows counts about 4,700 more).
/// About 1,700 more since keys and reads of an `any` throw all they refuse (#8453): a read whose
/// error goes on is a call of `Glue::ProxyGetTry` (133), and `Reflect.get` +316, the `get` trap's
/// read +400, `viewGet` +118. That call takes the instance the slots' glue calls; with one of its
/// own it was 3,317 more. 106,587 on Windows and 100,879 on Linux before, 108,312 and 102,617 with it.
const READ_BUDGET: usize = 110_000;

#[test]
fn one_proxy_stays_within_its_budget() {
    let ir = release_ir(READ);
    let lines = ir_lines::without_checks(&ir);
    assert!(
        lines <= READ_BUDGET,
        "one `new Proxy` is {lines} lines of release IR, over its budget of {READ_BUDGET}"
    );
    // The `get` trap's read stands twice: the one the glue calls, and the one that takes its
    // caller's place as an argument. A third (about 3,300 lines) says a line of std's own.
    let reads = (ir.lines())
        .filter(|l| {
            l.starts_with("define ") && l.contains("N5ProxyM29_ef_bf_bfSymbol_28proxyGet_29")
        })
        .count();
    assert!(
        reads <= 2,
        "the `get` trap's read is compiled {reads} times"
    );
    // Nothing formats a dynamic value: no quoting of a string inside a container
    // (std/lang/hooks/inspect_quote, about 2,100 lines), which only format glue reaches.
    assert!(
        !ir.contains("inspect__quote"),
        "the quoting of strings in containers for a program that prints a number"
    );
}

/// A program that prints an `any`, without a proxy.
const PRINTS_ANY: &str = "const a: any = { a: 1 };\nconsole.log(a.a);\n";

/// Lines of release IR for `PRINTS_ANY`: 42,321 when the budget was set. The value may be an
/// object or an array, which `console.log` breaks across lines as Node does, so the program has
/// std's line breaking (#3508): about 25,300 lines, of std/lang/hooks/inspect_layout_parse
/// (18,300), inspect_layout_render (4,200), inspect_layout_width, inspect_layout_container,
/// inspect_layout_pieces and inspect_layout. A real build links it prebuilt
/// (velt/lang/hooks/inspect_layout_text), but `--emit llvm` compiles it in. A program that
/// prints only numbers, strings and booleans has none of it
/// ([`one_proxy_stays_within_its_budget`]). About 1,000 more since the layout is kept between
/// values (#3986: `Layout.reuse` and `release`, inspect_layout_cache's `giveLayout` and
/// `firstSlot`, in place of the constructor), which saves its allocations for every value printed.
/// About 2,100 more since a string's byte slice is std's (#2196): the layout's pieces
/// (inspect_layout's `replaceTail`, inspect_layout_parse's entries) are cut by `byteSlice`, with
/// the same `countUnits` and SIMD helpers as [`READ_BUDGET`]'s. About 7,400 more on Windows
/// since std writes stdout and stderr (#2196): the writer, as for `READ`. About 2,600 more since
/// strings inside containers are quoted by std (#2196): the value may hold strings, and
/// std/lang/hooks/inspect_quote (about 2,100 lines) and `inspectStr`'s plain-ASCII path inlined
/// into the format glue are prebuilt the same way. About 1,400 more on Windows since the
/// writer's lock waits on a word (std/lang/hooks/stdout_lock and word_wait_win32).
/// About 540 more since the end of a panic is std's (#2196): a member read through `any` can
/// panic, as for `READ` (std/lang/hooks/panic's `panicKeyText` 391 lines, `panicExit` 152, on
/// Windows): 55,882 on Windows then, 59,450 with the quoting (57,404 on Linux). About 460 more
/// since std copies and drops a heap string (#2196): str_core's `strClone` and `strDrop`, as for
/// `READ`: 59,733 on Windows. About 2,900 more since a string's `a + b` is std's (#2196):
/// `strConcat`, `joinedText` and `loneOf`, as for `READ`, called by messages inlined into its
/// main function and an index out of bounds: 62,628 on Windows. About 10,200 more since
/// lowering's string builder is std's (#2196): the builder hooks and `strAppend`, as for `READ`:
/// 72,987 on Windows with all of the above. About 3,100 more since std's own builder calls are
/// std's builder (#2196): inspect_quote's `quotedText` builds the quoted text through it (3,142
/// lines, 1,577 before), and str_core's `strbufAdopt` (790) and `strbufFinish` (363) and
/// builder_push's `pushCounted` (320) are functions of their own; `byteSlice` +168. 76,122 on
/// Windows, 72,631 on Linux. About 400 more since a string that owns its bytes is std's (#2196):
/// `ownedText` (353) and builder_push's `pushText` (786) out of line, with `quotedText` 755
/// fewer. 76,507 on Windows, 73,009 on Linux.
/// About 1,080 more since `%o` inspects as Node's `showHidden: true, depth: 4` (#4584): the
/// layout's `compact` rule (inspect_layout_parse's `container`), the grouping of an array's
/// `[length]` (inspect_layout_container's `lastLength` and `hiddenNumbers`) and the short-value
/// check's nesting count (inspect_layout_text's `shallow`): 77,792 on Windows with all of the
/// above, 74,291 on Linux. About 530 more since the start-up CPU check's work is a prebuilt hook
/// module, as for [`READ_BUDGET`]: 78,861 on Windows (79,711 with `putText` inlined). About
/// 1,290 more since a builder's literal push copies short pieces in place (append_write's
/// `writeAscii`, inlined into str_core's `strPushText` and builder_push's `pushInline` and
/// `pushText`, about 313 lines each, and into inspect_quote's `quotedText`, 291; `writeLong`
/// 62): 80,123 on Windows. About 870 more since `byteSlice` cuts a short piece in place (#5228):
/// std/lang/string/byte_slice's `longPiece` (1,193 lines) and the copies `inlinedWide` (540) and
/// `block` (276) are functions of their own, with `byteSlice` 1,146 fewer (623): 81,055 on
/// Windows (80,189 before), 78,242 on Linux (77,376 before). About 660 more since an error prints as
/// in Node, without the call places (#7478): inspect_layout_parse's `container` +730 and `entry` -468,
/// and inspect_layout_width's `utf16Units` (276), a function of its own: 81,822 on Windows, 79,021 on
/// Linux (78,361 before). 1,653 more on Windows since std's callers of `joinedText`
/// (std/lang/string/text_parts.velt) always have it inlined, so that a program is the same whatever
/// the build cache holds (#7569): 83,475 there. LLVM inlined it on Linux before too, which stays at 79,021.
/// A real build links them prebuilt. About 2,830 more since `a.a` of a `null` throws (#7066), where it
/// ended the program by a panic: std's `keyTypeError` makes the `TypeError` (555 lines), whose class
/// comes along (`errorText` 315, the rest of `Error` about 390), and `main` reports what nobody catches
/// (1,467): 86,304 on Windows, 81,853 on Linux.
const PRINTS_ANY_BUDGET: usize = 87_000;

#[test]
fn printing_an_any_stays_within_its_budget() {
    let lines = ir_lines::without_checks(&release_ir(PRINTS_ANY));
    assert!(
        lines <= PRINTS_ANY_BUDGET,
        "printing an `any` is {lines} lines of release IR, over its budget of {PRINTS_ANY_BUDGET}"
    );
    // And the line breaking is what a scalar leaves out.
    let scalar = release_ir("const a: any = { a: 1 };\nconsole.log(a.a as number);\n");
    assert!(
        !scalar.contains("inspect__layout"),
        "line breaking for a number"
    );
}

/// `o[i]` of a string held as `any` (std/lang/hooks/any_methods.velt `anyCharIndex`) brings the positions of
/// non-ASCII text, about 6,400 lines. Only a program that indexes an `any` has it, not one that
/// reads a member.
#[test]
fn a_member_read_brings_no_string_index() {
    let has = |src: &str| release_ir(src).contains("cutWide");
    assert!(!has(PRINTS_ANY));
    assert!(!has(
        "const a: any = \"abc\";\nif (a.length === 3) {\n  console.log(\"x\");\n}\n"
    ));
    assert!(has(
        "const a: any = \"abc\";\nif (a[1] === \"b\") {\n  console.log(\"x\");\n}\n"
    ));
}

/// std's `strEquals` (std/lang/hooks/str_key.velt) is a string's `==` in every program that
/// compares strings, `any` tables included. The LLVM backend replaces each call with its own
/// helper (`velt.str_eq`), so a release module leaves the Velt body (about 1,200 lines) out.
#[test]
fn string_equality_is_the_backends_helper_in_release() {
    for src in [
        PRINTS_ANY,
        "const a = process.argv[0];\nconsole.log(a == \"x\");\n",
    ] {
        let ir = release_ir(src);
        assert!(
            !ir.contains("strEquals"),
            "the body of `strEquals` in a release module"
        );
    }
    let ir = release_ir("const a = process.argv[0];\nconsole.log(a == process.argv[1]);\n");
    assert!(
        ir.contains("@velt.str_eq"),
        "`==` of two strings without the helper"
    );
}

/// A string held as `any` converts to a number with std's `Number(s)` (velt/lang/number/parse,
/// about 9,000 lines of release IR with the parsing it reaches), through its `any` table's
/// `ToNumber` entry. The entry is made only where a string held as `any` may be converted:
/// `x == null` and `===` of two `any`s convert nothing (#2196).
#[test]
fn number_parsing_only_where_an_any_string_may_be_converted() {
    for (what, src) in [
        ("one `new Proxy`", READ),
        ("printing an `any`", PRINTS_ANY),
        (
            "`==` with `null` and `===` of two `any`s",
            "const a: any = \"1\";\nconst b: any = 2;\nconsole.log(a == null, a === b);\n",
        ),
    ] {
        assert!(
            !release_ir(src).contains("number__parse"),
            "number parsing for {what}"
        );
    }
    for (what, src) in [
        ("`a * 2`", "const a: any = \"12\";\nconsole.log(a * 2);\n"),
        (
            "`a == 12`",
            "const a: any = \"12\";\nconst b: any = 12;\nconsole.log(a == b);\n",
        ),
        (
            "`Number(a)`",
            "const a: any = \"12\";\nconsole.log(Number(a));\n",
        ),
    ] {
        assert!(
            release_ir(src).contains("number__parse"),
            "no number parsing for {what}"
        );
    }
}

#[test]
fn array_algorithms_only_when_a_method_can_be_called() {
    let ir = release_ir(READ);
    // Small enough to be inlined in release: the debug IR has its definition.
    assert!(
        !ir_of(READ, &[]).contains("proxyFind"),
        "`find` in a program that calls none"
    );
    for name in ["proxySplice", "proxySort", "proxySearch", "proxyReverse"] {
        assert!(!ir.contains(name), "`{name}` in a program that calls none");
    }
    let ir = release_ir("const p = new Proxy([2, 1] as any, {});\np.sort();\n");
    assert!(ir.contains("proxySort"), "`p.sort()` needs its algorithm");
    assert!(!ir.contains("proxySplice"), "`p.sort()` isn't `splice`");
    // Read as a value and run by `call`, the method isn't named by a call.
    let ir = release_ir("const p = new Proxy([2, 1] as any, {});\nconst f = p.sort;\nf.call(p);\n");
    assert!(ir.contains("proxySort"), "`f.call(p)` runs `sort`");
    assert!(!ir.contains("proxySplice"), "`p.sort` read isn't `splice`");
    // The same of `Array.prototype`, in a program that makes no proxy.
    let ir = release_ir(
        "const f = (Array.prototype as any)[\"sort\"];\nconst xs = [2, 1];\nf.call(xs);\n",
    );
    assert!(ir.contains("proxySort"), "`f.call(xs)` runs `sort`");
    assert!(!ir.contains("proxySplice"), "`sort` alone was read");
    let ir = release_ir(
        "const p = Array.prototype as any;\nfunction g(k: string, xs: number[]) { p[k].call(xs); }\ng(\"sort\", [2, 1]);\n",
    );
    assert!(ir.contains("proxySplice"), "`p[k]` can be any method");
}

/// The names of the array methods `anyMethodCalled("…")` asks about in `text`.
fn method_names(text: &str) -> std::collections::BTreeSet<String> {
    let key = "anyMethodCalled(\"";
    text.match_indices(key)
        .filter_map(|(at, _)| {
            let rest = &text[at + key.len()..];
            rest.find('"').map(|end| rest[..end].to_string())
        })
        .collect()
}

/// `proxyArrayInvoke` keeps the records of holes (velt/lang/proxy/holes) only in a program that
/// can call an algorithm whose trap calls make them: its list of method names is every name an
/// algorithm of velt/lang/proxy is compiled for. A method left out of it would run its algorithm
/// without the records.
#[test]
fn hole_records_whenever_an_algorithm_can_run() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std/lang/proxy");
    let (start, end) = (
        "export function proxyArrayInvoke(",
        "function recordedInvoke(",
    );
    let mut guard = None;
    let mut algorithms = std::collections::BTreeSet::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".velt") || name.ends_with(".test.velt") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let Some(a) = text.find(start) else {
            algorithms.extend(method_names(&text));
            continue;
        };
        let b = a + text[a..]
            .find(end)
            .expect("recordedInvoke after proxyArrayInvoke");
        guard = Some(method_names(&text[a..b]));
        algorithms.extend(method_names(&text[..a]));
        algorithms.extend(method_names(&text[b..]));
    }
    let guard = guard.expect("proxyArrayInvoke in std/lang/proxy");
    assert!(!algorithms.is_empty(), "no algorithm found");
    assert_eq!(
        guard, algorithms,
        "proxyArrayInvoke's list of methods differs from the algorithms'"
    );
    // A program that can call none keeps no records (its `length` read is still a trap call);
    // one that reads a method by a computed name and calls it can call every one.
    // `recordedInvoke` is inlined into `proxyArrayInvoke`; the records' functions are not.
    let ir = release_ir(READ);
    for name in ["methodBegin", "methodEnd"] {
        assert!(!ir.contains(name), "`{name}` for `p.a`");
    }
    let computed = "const p = new Proxy([1, 2] as any, {});\nconst m: string = \
                    [\"po\", \"p\"].join(\"\");\nconsole.log(p[m].call(p) as number);\n";
    assert!(
        release_ir(computed).contains("methodBegin"),
        "`p[m].call(p)` can run any algorithm: it keeps the records"
    );
}

#[test]
fn accessors_only_where_a_type_has_one() {
    // `Reflect.get` with a receiver asks for an accessor: no code in a program without any.
    for name in ["accessorOf", "anyaccessor"] {
        assert!(!release_ir(READ).contains(name), "`{name}` for `p.a`");
    }
    let getter = include_str!("../../../tests/golden/lang/proxy_getter_receiver.velt");
    assert!(release_ir(getter).contains("anyaccessor"));
}

#[test]
fn a_member_only_when_its_name_is_called() {
    // Debug IR: nothing is inlined, so a function that is compiled has its own definition.
    let class = "class C {\n  usedOne(): number {\n    return 1;\n  }\n  otherOne(): number {\n    return 2;\n  }\n}\nconst c: any = new C();\nconsole.log(c.usedOne());\n";
    let ir = ir_of(class, &[]);
    let defined = |name: &str| {
        ir.lines()
            .any(|l| l.starts_with("define ") && l.contains(name))
    };
    assert!(defined("usedOne"), "the called method is compiled");
    assert!(!defined("otherOne"), "the other one isn't");
}

/// The string comparisons in the `AnyCall` glue of class `C` of `src`, in debug IR.
fn call_compares(src: &str) -> usize {
    let ir = ir_of(src, &[]);
    let body = ir
        .split("\ndefine ")
        .find(|f| {
            f.lines()
                .next()
                .is_some_and(|l| l.contains("@\"_Ganycall_1C\""))
        })
        .unwrap_or_else(|| panic!("no `AnyCall` glue of `C`"));
    body.lines()
        .take_while(|l| !l.starts_with('}'))
        .filter(|l| l.contains("str_eq"))
        .count()
}

#[test]
fn a_slot_compares_only_the_names_called() {
    let class = "class C {\n  f: () => number = () => 1;\n  g: () => number = () => 2;\n  m(): number {\n    return 3;\n  }\n  n(): number {\n    return 4;\n  }\n}\nconst c: any = new C();\n";
    let one = call_compares(&format!("{class}c.m();\n"));
    assert_eq!(
        one, 1,
        "only `m`: no other member or `Object.prototype` name"
    );
    // Each of a field, a method and an `Object.prototype` name the type answers is compared once
    // it is called: its answer is made of the object's own type (`object_proto_call`). The other
    // names of `Object.prototype` are compared in the function all types share.
    let field = call_compares(&format!("{class}c.m();\nc.f();\n"));
    assert_eq!(field, 2);
    let method = call_compares(&format!("{class}c.m();\nc.n();\n"));
    assert_eq!(method, 2);
    let proto = call_compares(&format!("{class}c.m();\nc.hasOwnProperty(\"m\");\n"));
    assert_eq!(proto, 2);
}

#[test]
fn a_forwarding_trap_keeps_the_algorithms_out() {
    let program = |handler: &str| {
        format!("const log: any[] = [];\nconst p: any = new Proxy([1] as any, {handler});\nconsole.log(p.length, p[0]);\n")
    };
    for trap in [
        "get(t: any, k: any, r: any) {\n    log.push(k);\n    return Reflect.get(t, k, r);\n  }",
        "get(t: any, k: any, r: any) {\n    const v = Reflect.get(t, k, r);\n    return v;\n  }",
        "get: (t: any, k: any) => t[k]",
    ] {
        let src = program(&format!("{{\n  {trap},\n}}"));
        assert!(!release_ir(&src).contains("proxySort"), "{trap}");
    }
    for trap in [
        "get(t: any, k: any, r: any) {\n    return Reflect.get(t, k.slice(1), r);\n  }",
        "get(t: any, k: any, r: any) {\n    k = \"sort\";\n    return Reflect.get(t, k, r);\n  }",
        "get(t: any, k: any, r: any) {\n    const n = k + \"\";\n    return Reflect.get(t, n, r);\n  }",
        "get(t: any, k: any = \"sort\", r?: any) {\n    return Reflect.get(t, k, r);\n  }",
        "get(t: any, k: any, r: any) {\n    const f = () => Reflect.get(t, k, r);\n    return f();\n  }",
    ] {
        let src = program(&format!("{{\n  {trap},\n}}"));
        assert!(release_ir(&src).contains("proxySort"), "{trap}");
    }
    // Written elsewhere, a handler can be reached by more than the proxy.
    let held = "const h: any = {\n  get(t: any, k: any, r: any) {\n    return Reflect.get(t, k, r);\n  },\n};\n";
    assert!(release_ir(&format!("{held}{}", program("h"))).contains("proxySort"));
}

#[test]
fn a_chain_of_calls_takes_no_pass_per_link() {
    let dir = test_dir::TestDir::new();
    let src = include_str!("../../../tests/golden/lang/any_call_chain_long.velt");
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "llvm"])
        .env("VELT_LOWER_PROFILE", "1")
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(out.status.success());
    let log = String::from_utf8_lossy(&out.stderr);
    let grew = log
        .lines()
        .filter(|l| l.contains("grew") && l.contains("any_call_keys"));
    assert_eq!(grew.count(), 0, "{log}");
}

#[test]
fn a_list_read_makes_no_typed_array_tables() {
    let src = "const u = new Uint8Array(1);\nfunction one(this: any, a: any): any {\n  return this;\n}\nconst f: any = one;\nconsole.log(u.length, f.apply(null, [1]));\n";
    // Debug IR: a table's glue keeps its name, the class is `TypedArray`, and each subclass's
    // members come with it.
    let ir = ir_of(src, &[]);
    let tables = ir
        .lines()
        .filter(|l| l.starts_with("define ") && l.contains("_Gany") && l.contains("TypedArray"));
    assert_eq!(tables.count(), 0, "`any` tables of `TypedArray`");
}

/// A module constant table of numbers (velt_vir `lower/tables.rs`) passed to a parameter that
/// only reads it is the read-only data stored once, also where `u64[]` is a counted array that may
/// be a view (`held as u64[]` with a `Proxy` in the program). It was evaluated into a new array at
/// each such call (#5320): std's P-256 base table, 18,944 words read by `u64x2.load` four times a
/// window, made one function 910,442 lines of release IR and clang took 21 minutes over it.
#[test]
fn a_table_given_to_a_reading_param_is_its_stored_data() {
    let src = "const TABLE: u64[] = [1234567890123, 2, 3, 4, 5, 6, 7, 8];
               function first(xs: u64[], at: usize): u64 {
  return xs[at];
}
               function main() {
  const tags = new Proxy(new Map<string, number>(), {});
                 const held: any = [1, 2];
  const words = held as u64[];
                 console.log(first(TABLE, 0), words.length, tags.size);
}
";
    let ir = release_ir(src);
    let written = ir.lines().filter(|l| l.contains("store i64 1234567890123"));
    assert_eq!(
        written.count(),
        0,
        "the table evaluated into an array at the call"
    );
}

/// The functions whose name has `part` in the release IR of `src`.
fn functions_of(src: &str, part: &str) -> usize {
    let ir = release_ir(src);
    let named = |l: &&str| l.starts_with("define ") && l.contains(part);
    ir.lines().filter(named).count()
}

/// The executor is for programs that run something on it. The report of an accessor's or a trap's
/// error with nowhere to go (std/lang/record/uncaught.velt) was an `async` function, and one of
/// those that a program may call loads the executor: a `Proxy` in a generic function took 778
/// functions and 110,000 lines of VIR where it takes 480 and 53,000 now.
#[test]
fn a_proxy_brings_no_executor() {
    let generic = "function reactive<T extends object>(t: T): T {
  return new Proxy(t, {
    get(o, k, r) {
      return Reflect.get(o, k, r);
    },
  });
}
const s = reactive({ count: 0, name: \"a\" });
console.log(s.count);
";
    let array =
        "const s = new Proxy({ xs: [1, 2] }, {});\ns.xs.push(3);\nconsole.log(s.xs.length);\n";
    let define = "const r: Record<string, any> = {};
Object.defineProperty(r, \"a\", { get() { return 1; }, configurable: true });
console.log(r.a);
";
    for src in [READ, generic, array, define] {
        assert_eq!(functions_of(src, "sched"), 0, "{src}");
    }
    // What the test looks for is there in a program with a task.
    assert!(functions_of("setTimeout(() => console.log(1), 1);\n", "sched") > 0);
}

/// A generator that calls through `any`, given to an iterable type: what it throws is thrown where
/// the values are read.
const READ_AS_ITERABLE: &str = "const api: any = { check: (k: number) => { if (k < 0) throw new Error(\"a\"); return k; } };
function* each(n: number): Generator<number> { for (let i = 0; i < n; i++) yield api.check(i) as number; }
function sum(xs: Iterable<number>): number { let s = 0; for (const x of xs) s += x; return s; }
try { api.check(-2); } catch (e) { console.log(\"caught\"); }
console.log(sum(each(3)));
";

/// That needs no task, so a program without async code gets no executor for it (about 210 KB of a
/// release executable, #6680).
#[test]
fn a_generator_read_as_an_iterable_brings_no_executor() {
    let run = "P4langP5hooksP10sched__run";
    let ir = release_ir(READ_AS_ITERABLE);
    assert!(!ir.contains(run), "the executor in a program without tasks");
    // The same name in a program with one: the test looks for the right one.
    let task =
        format!("{READ_AS_ITERABLE}async function later() {{ await sleep(1); }}\nlater();\n");
    assert!(release_ir(&task).contains(run), "no executor for a task");
}

/// `Object.keys` of an object that a variable of another type sees too: the list a record gives
/// for it is std's, made for the call, so no `string[]` of the program may be a view of an array held
/// as `any`. It was, and each use of one had the code for a view: 873 functions where it takes 771.
#[test]
fn a_list_of_keys_is_no_array_view() {
    let two = "type P = { a: number; b: string; c?: number };
const pr: P = new Proxy<P>({ a: 5, b: \"p\" }, {});
const one: P = { a: 1, b: \"x\" };
const seen: { a?: number } = one;
console.log(pr.a, seen.a ?? 0, Object.keys(one).length);
";
    let views = "hooksP11array__viewN15arrayViewSyncAt_T6string";
    assert_eq!(functions_of(two, views), 0);
    // What the test looks for is there in a program that has such a view.
    let view = format!("{two}const xs: any = [\"a\", 1];\nconst ys = xs as string[];\nys.push(\"b\");\nconsole.log(xs.length);\n");
    assert!(functions_of(&view, views) > 0);
}
