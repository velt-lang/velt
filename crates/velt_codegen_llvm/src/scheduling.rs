//! The order of optimized x86-64 code before it gets registers: clang's options for it.
//!
//! The CPU has 16 vector registers (without AVX-512) and as many general ones, and LLVM keeps the
//! order of the IR there, in which an unrolled loop of float math has more values alive than that:
//! spills and reloads. `list-hybrid` orders each block to keep few values alive, balanced with
//! latency; the machine scheduler runs after it as before. arm64 has 32 registers of each kind and
//! keeps LLVM's choice.
//!
//! It also moves comparisons away from the additions before them, where two of LLVM's choices add
//! an instruction each: pulling a comparison up to the user of its flags (which leaves a `mov` and
//! an `add` for a `lea`), and, for a CPU level, splitting `lea d(a,b)` in two for the Intel CPUs
//! before Ice Lake, wherever no flags are in use. A CPU that `--cpu` names keeps its own tuning.
//!
//! These are LLVM's internal options, which a version of it may drop. The pinned LLVM has them (a
//! test compiles with them for every x86-64 target, and a zig bump runs it). Another clang
//! (`$VELT_CLANG`, the system's where zig can't be had) is asked, and compiles without them when it
//! refuses: the code is then in LLVM's own order, slower for such loops and otherwise the same.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use velt_codegen_cl::CodeCache;

use crate::clang_probe::{memo, probe_limit, try_compile_with, Failure};
use crate::clang_zig::Clang;
use crate::target::Target;

const ORDER: &[&str] = &[
    "-mllvm",
    "-pre-RA-sched=list-hybrid",
    "-mllvm",
    "-disable-sched-physreg-join",
];
const WHOLE_LEA: &[&str] = &["-Xclang", "-target-feature", "-Xclang", "-slow-3ops-lea"];

/// The options for optimized code for `target`; none but on x86-64.
pub(crate) fn args(target: &Target) -> impl Iterator<Item = &'static str> {
    let level = match target.cpu.as_deref() {
        None | Some("baseline") => true,
        Some(cpu) => cpu.starts_with("x86-64"),
    };
    let (order, lea) = match (target.triple.starts_with("x86_64"), level) {
        (false, _) => (&[][..], &[][..]),
        (true, true) => (ORDER, WHOLE_LEA),
        (true, false) => (ORDER, &[][..]),
    };
    order.iter().chain(lea).copied()
}

/// [`args`], or none when `clang`, the one in use, does not take them.
pub(crate) fn args_for(clang: &Clang, target: &Target) -> impl Iterator<Item = &'static str> {
    let taken = args(target).next().is_none()
        || crate::clang_search::clang_is_pinned()
        || taken(clang, target);
    args(target).filter(move |_| taken)
}

/// Whether `clang` compiles with [`args`] for `target`: asked once per process, and kept across
/// builds in the probes' memo.
fn taken(clang: &Clang, target: &Target) -> bool {
    static TAKEN: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let known = TAKEN.get_or_init(Default::default);
    let id = format!("{clang:?} {} {:?}", target.triple, target.cpu);
    // The lock is held while asking: the units compiled at once ask together.
    let Ok(mut known) = known.lock() else {
        return false;
    };
    *known.entry(id).or_insert_with(|| {
        let version = crate::clang_search::clang_version();
        ask(clang, version.as_deref(), target, memo())
    })
}

/// The answer kept in `memo` for this clang at this version, else the clang's own: only a yes or a
/// refusal is kept, as anything else (a timeout) may not happen next time.
pub(crate) fn ask(
    clang: &Clang,
    version: Option<&str>,
    target: &Target,
    memo: Option<&dyn CodeCache>,
) -> bool {
    let mut args = crate::clang::compile_args(target, true);
    args.extend(self::args(target).map(String::from));
    args.extend(["-", "-o", "-"].map(String::from));
    // The clang, its version and the arguments: what keys an object, without a program.
    let key = crate::clang::object_key(clang, version, &args, "velt scheduling options");
    match memo.and_then(|m| m.get(&key)).as_deref() {
        Some(b"yes") => return true,
        Some(b"no") => return false,
        _ => {}
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let answer = match try_compile_with(clang.command(), &args, probe_limit()) {
        Ok(()) => true,
        Err(Failure::Refused(_)) => false,
        Err(_) => return false,
    };
    if let Some(memo) = memo {
        memo.put(&key, if answer { b"yes" } else { b"no" });
    }
    answer
}
