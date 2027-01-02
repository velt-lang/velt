//! Reference counts a borrow does not need: a typed array element write on a `const` receiver
//! (no `<receiver>` temporary, sema `accessor_rmw.rs`), and a borrow through a counted object
//! passed to a quiet callee (no stabilizing share, velt_vir `lower/quiet.rs`) or to one quiet for
//! borrows (it pushes onto an array and throws through a `never` helper), while a callee that may
//! replace what the borrow goes through still gets one. A call of a `never` function that throws
//! has no Ok path after it (`Function::cold`). In a release build, a local that only reads a
//! field's array keeps no count (velt_opt `borrowed_copies/counted`). std's brotli decoder reads
//! its block switches with no count (`Bits.symbol` is always inlined) and its distance codes from
//! the command loop's locals. And the literals of a conditional an array pattern takes apart, which
//! need no array at all (sema `pattern_tuples.rs`). And one it does need: an argument whose class holds
//! what a hook replaces only by way of a class that holds it back is a share, whichever is asked first.

use std::path::Path;

use veltc::cli::Emit;
use veltc::driver::{self, BuildOptions, Session};

/// The debug VIR of `tests/borrow_counts/<name>.velt` (no inlining: one function per function).
fn vir(name: &str) -> String {
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/borrow_counts")
        .join(format!("{name}.velt"));
    debug_vir(input)
}

fn debug_vir(input: std::path::PathBuf) -> String {
    let opts = BuildOptions {
        input,
        release: false,
        emit: Emit::Vir,
        ..Default::default()
    };
    let mut sess = Session::new();
    match driver::compile(&mut sess, &opts) {
        Ok(program) => program.to_string(),
        Err(e) => panic!("{e:?}\n{}", sess.render_diagnostics()),
    }
}

/// The release VIR of `tests/borrow_counts/<name>.velt`.
fn release_vir(name: &str) -> String {
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/borrow_counts")
        .join(format!("{name}.velt"));
    release_vir_of(&input)
}

/// The release VIR of the program at `input`.
fn release_vir_of(input: &Path) -> String {
    let input = input.to_path_buf();
    let opts = BuildOptions {
        input,
        release: true,
        emit: Emit::Vir,
        ..Default::default()
    };
    let mut sess = Session::new();
    match driver::compile(&mut sess, &opts) {
        Ok(program) => program.to_string(),
        Err(e) => panic!("{e:?}\n{}", sess.render_diagnostics()),
    }
}

/// The text of the function whose symbol contains `name`.
fn function<'a>(vir: &'a str, name: &str) -> &'a str {
    let start = vir
        .match_indices("\nfn#")
        .map(|(i, _)| i + 1)
        .find(|&i| vir[i..].lines().next().is_some_and(|l| l.contains(name)))
        .unwrap_or_else(|| panic!("no function `{name}` in\n{vir}"));
    let end = vir[start + 1..]
        .find("\nfn#")
        .map_or(vir.len(), |e| start + 1 + e);
    &vir[start..end]
}

#[test]
fn const_typed_array_receiver_needs_no_temporary() {
    let vir = vir("receiver");
    assert!(!vir.contains("// <receiver>"), "{vir}");
}

#[test]
fn quiet_callees_get_borrows_without_counts() {
    let vir = vir("quiet");
    let quiet = function(&vir, "viaQuiet");
    assert!(
        !quiet.contains("_Gdrop_8u8_5b_5d") && !quiet.contains(", 1_u64\n"),
        "{quiet}"
    );
    let callback = function(&vir, "viaCallback");
    assert!(callback.contains("_Gdrop_8u8_5b_5d"), "{callback}");
}

#[test]
fn callees_quiet_for_borrows_get_borrows_without_counts() {
    let vir = vir("borrows");
    let quiet = function(&vir, "_V9viaDecode(");
    assert!(
        !quiet.contains("_Gdrop_8u8_5b_5d") && !quiet.contains(", 1_u64\n"),
        "{quiet}"
    );
    // The `never` helper is lent the borrow: it may run after the helper replaced it.
    let lending = function(&vir, "viaDecodeLending");
    assert!(lending.contains("_Gdrop_8u8_5b_5d"), "{lending}");
}

/// `tests/golden/lang/part_replaced_beside_cycle.velt`: the two arguments of `t1` and `t2`, given in
/// the one order and in the other, are shares in both, and so are the three of `t3`. Each `push` on an
/// array of a class that is shared has a count as well.
#[test]
fn a_part_replaced_in_a_cycle_of_classes_is_a_share_in_each_order() {
    let vir = vir("../../../../tests/golden/lang/part_replaced_beside_cycle");
    for (name, counts) in [
        ("internal _V2t1(", 3),
        ("internal _V2t2(", 3),
        ("internal _V2t3(", 5),
    ] {
        let f = function(&vir, name);
        assert_eq!(f.matches(" as u64), 1_u64\n").count(), counts, "{f}");
    }
}

/// `a ??= v` and `a ||= v` test what `a` holds and write only when they assign (#5801): what is kept
/// is not read, counted and written back.
#[test]
fn a_logical_assignment_counts_nothing_it_keeps() {
    let vir = vir("logical_kept");
    for name in ["_V5field(", "_V7element("] {
        let f = function(&vir, name);
        assert!(!f.contains("_Gshare"), "{f}");
    }
}

#[test]
fn a_throwing_never_call_has_no_ok_path() {
    let vir = vir("never");
    let check = function(&vir, "_V5check(");
    // The branch on the result's tag: the error goes on, the Ok side is unreachable.
    assert!(check.contains("unreachable"), "{check}");
}

#[test]
fn a_local_reading_a_field_array_keeps_no_count() {
    let vir = release_vir("field_copy");
    let sum = function(&vir, "ReaderM3sum(");
    // No count word (8 bytes before the array) is touched, and nothing is freed.
    assert!(
        !sum.contains("-8_i64") && !sum.contains("velt_heap_free"),
        "{sum}"
    );
}

#[test]
fn quiet_methods_get_borrowed_receivers() {
    let vir = vir("method");
    let at = function(&vir, "CursorM2at(");
    // `this.db` is lent to `offset` without a share and its release.
    assert!(!at.contains("_Gdrop_") && !at.contains("-8_i64"), "{at}");
}

#[test]
fn a_fresh_value_beside_a_map_keeps_the_map_layout() {
    // `this.routes.set(k, new R(1))` moves nothing that holds `this.routes`: no share, so Map's
    // slot array stays in place, as when the value is a local first.
    let layout = |vir: &str| -> Vec<String> {
        let lines = vir.lines().filter(|l| l.contains(" Map object "));
        lines
            .map(|l| l.split_once(' ').map_or(l, |x| x.1).to_string())
            .collect()
    };
    let fresh = layout(&vir("fresh_beside"));
    assert!(!fresh.is_empty());
    assert_eq!(fresh, layout(&vir("fresh_beside_local")));
}

#[test]
fn brotli_block_switches_take_no_counts() {
    // std's `Bits.symbol` is not quiet (`fill` hands its buffer field to a vector load), so a
    // call of it from the command loop's block switches (`s.br.symbol(s.tables, …)`) shares
    // `s.br` and `s.tables`. It is always inlined, which leaves no call and so no share.
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/std/compress_brotli.velt");
    let vir = release_vir_of(&input);
    let commands = function(&vir, "commandsN14decodeCommands");
    assert!(!commands.contains("BitsM6symbol"), "{commands}");
}

#[test]
fn brotli_distance_codes_read_from_the_loops_locals() {
    // The command loop's bit reader is in locals. A distance code read through `s.br` writes them
    // back, may call `Bits.fill` and reads them again, for each distance; the calls left are the
    // block switches'.
    let input =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/std/compress_brotli.velt");
    let vir = release_vir_of(&input);
    let commands = function(&vir, "commandsN14decodeCommands");
    let fills = commands.matches("bitsN4BitsM4fill").count();
    assert!(fills <= 8, "{fills} calls of `Bits.fill`: {commands}");
}

#[test]
fn a_function_in_a_field_is_kept_only_where_an_argument_may_replace_it() {
    let vir = vir("field_calls");
    // A kept function's environment is counted up before the call and down after it.
    let kept = |name: &str| function(&vir, name).contains("-8_i64");
    assert!(kept("4HookM6handed"), "{vir}");
    // Two records, and two arrays of numbers, lead to no function.
    assert!(!kept("4HeapM7records"), "{vir}");
    assert!(!kept("4HeapM7indexed"), "{vir}");
    assert!(!kept("8elements"), "{vir}");
}

#[test]
fn a_destructured_conditional_of_literals_allocates_nothing() {
    let vir = vir("pair");
    for f in ["_V4pair", "_V4swap"] {
        let f = function(&vir, f);
        assert!(!f.contains("lloc") && !f.contains("_Gdrop"), "{f}");
    }
}

#[test]
fn a_function_called_with_its_owner_is_kept_only_where_a_function_value_may_replace_it() {
    // Its listeners write a `Count` only, which leads to no function: no count is taken.
    let quiet = vir("listeners");
    for name in ["7EmitterM4fire", "7EmitterM6single", "7EmitterM5given"] {
        let text = function(&quiet, name);
        assert!(!text.contains("-8_i64"), "{text}");
    }
    // One that assigns the field it is called from, by itself, is kept: its share goes down
    // where the call is, and its environment is dropped with the last one.
    let handed = vir("field_calls");
    let text = function(&handed, "4HookM6handed");
    assert!(
        text.contains("add ") && text.contains("sub ") && text.contains("-8_i64"),
        "{text}"
    );
}

/// A checked numeric field read never transfers ownership of the object.
/// The same cast saved across a callback still needs its own reference.
#[test]
fn an_immediate_read_borrows_through_the_class_check() {
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden/lang/cast_field_borrow.velt");
    let vir = debug_vir(input);
    let read = function(&vir, "_V5width(");
    let saved = function(&vir, "_V6around(");
    let share = ": fn(ptr) -> ptr)";
    assert!(!read.contains(share), "{read}");
    assert!(read.contains("branch "), "{read}");
    assert!(saved.contains(share), "{saved}");
}
