//! Numbers printed as integers. std's float formatters pair up with twins for whole numbers: a
//! call of the hook `numberWrite` (`console.log(x)`), `numberText`, `numberPush`, `floatText` or
//! `floatPush` of a whole `x` below 2^53 becomes a call of its twin with `x as i64`: `intWrite`,
//! `intText` or `intPush`, or for `numberWrite` in a program without `intWrite`,
//! `wholeNumberWrite`. No conversion to `f64` once `x` is an integer, and no test in the
//! formatter.
//! `console.log` prints `-0` as `-0`, so for `numberWrite` `x` must not be `-0` either
//! (`` `${-0}` `` is `0`, which the integer prints). A call switches only to a twin the program
//! has ([`pairs`]). `floatText` and `floatPush` call theirs, so a program that has one has both.
//! `numberText` and `numberPush` don't (they go to std's float printing by role), and
//! `numberWrite` holds no integer writer (a printed float would make sema check the integer
//! printing). Its whole numbers have a writer of their own, `wholeNumberWrite`, which it calls:
//! `console.log` of a whole `number` takes `intWrite` where something else in the program, such
//! as printing an integer type, has it, and `wholeNumberWrite` otherwise. A debug build takes only
//! the twins that a formatter calls itself ([`own_pairs`]), which are there wherever it is: its
//! code of a function is kept for programs that have other functions. The
//! runtime's float printers have no integer twin left: the runtime prints no integer (#2197).

use velt_vir::vir::Place;
use velt_vir::vir::{Callee, FuncId, Function, Local, LocalDecl, Operand};
use velt_vir::vir::{Rvalue, Stmt, Terminator, Ty};

use super::fact::{Fact, TWO_53};
use super::Env;
use crate::callgraph::direct_calls;
use crate::srclocs::push_stmt;
use crate::KeptCalls;

/// A float formatter and the twin a call of a whole number turns into.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Formatter {
    /// The float formatter.
    float: Callee,
    /// Its twin.
    twin: Callee,
    /// Whether the float formatter prints `-0` as `-0`, so that `x` must not be `-0` either.
    neg_zero: bool,
    /// The index of the number among the arguments.
    at: usize,
}

#[cfg(test)]
impl Formatter {
    /// The float formatter and its twin, by symbol.
    pub(super) fn names(&self, funcs: &[Function]) -> (String, String) {
        let name = |c: &Callee| match c {
            Callee::Func(f) => funcs[f.0 as usize].symbol.clone(),
            _ => String::new(),
        };
        (name(&self.float), name(&self.twin))
    }
}

/// The float formatters' hooks and their twins, which take `x as i64`: (float one, twin, whether
/// the float one prints `-0` as `-0`, the index of the number among the arguments), each taking
/// the number at the same place. A float formatter takes its first twin the program has.
const HOOK_PAIRS: [(&str, &str, bool, usize); 6] = [
    (
        velt_common::std_hook!(number_write),
        velt_common::std_hook!(int_write),
        true,
        1,
    ),
    (
        velt_common::std_hook!(number_write),
        velt_common::std_hook!(whole_number_write),
        true,
        1,
    ),
    (
        velt_common::std_hook!(number_push),
        velt_common::std_hook!(int_push),
        false,
        1,
    ),
    (
        velt_common::std_hook!(number_text),
        velt_common::std_hook!(int_text),
        false,
        0,
    ),
    (
        velt_common::std_hook!(float_push),
        velt_common::std_hook!(int_push),
        false,
        1,
    ),
    (
        velt_common::std_hook!(float_text),
        velt_common::std_hook!(int_text),
        false,
        0,
    ),
];

/// The formatters of `funcs`, each float one with the first twin of it that `funcs` has.
pub(super) fn pairs(funcs: &[Function]) -> Vec<Formatter> {
    pairs_where(funcs, |_, _| true)
}

/// [`pairs`] with only the twins a float formatter calls itself (`kept` says what one without a
/// body here calls): what a call becomes doesn't depend on what else the program has.
pub(super) fn own_pairs(funcs: &[Function], kept: &KeptCalls) -> Vec<Formatter> {
    pairs_where(funcs, |float, twin| {
        let calls = kept.calls.get(&funcs[float].symbol).into_iter().flatten();
        direct_calls(&funcs[float]).any(|c| c.0 as usize == twin)
            || calls.into_iter().any(|c| *c == funcs[twin].symbol)
    })
}

/// [`pairs`] of the functions `takes` accepts, by index: the float formatter and its twin.
fn pairs_where(funcs: &[Function], takes: impl Fn(usize, usize) -> bool) -> Vec<Formatter> {
    let mut out: Vec<Formatter> = vec![];
    // A hook has one function per lock mode (`_L…` after its symbol); each pairs with the
    // twin of its mode.
    for (float, twin, neg_zero, at) in HOOK_PAIRS {
        let (fb, tb) = (
            velt_vir::mangle::mangle(float),
            velt_vir::mangle::mangle(twin),
        );
        for (fi, f) in funcs.iter().enumerate() {
            let Some(rest) = f.symbol.strip_prefix(fb.as_str()) else {
                continue;
            };
            if !(rest.is_empty() || rest.starts_with("_L")) {
                continue;
            }
            let float = Callee::Func(FuncId(fi as u32));
            if out.iter().any(|p| p.float == float) {
                continue;
            }
            let twin = format!("{tb}{rest}");
            let ti = funcs.iter().position(|g| g.symbol == twin);
            if let Some(ti) = ti.filter(|&ti| takes(fi, ti)) {
                out.push(Formatter {
                    float,
                    twin: Callee::Func(FuncId(ti as u32)),
                    neg_zero,
                    at,
                });
            }
        }
    }
    out
}

/// Is `symbol` a float formatter? Whether a call of one can go to its twin is told by its body
/// ([`own_pairs`]), so a debug build has it in the program, and doesn't link one compiled before:
/// a caller's code would go by whether the build cache had it.
pub fn is_float_formatter(symbol: &str) -> bool {
    static SYMBOLS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let symbols = SYMBOLS
        .get_or_init(|| (HOOK_PAIRS.iter().map(|p| velt_vir::mangle::mangle(p.0))).collect());
    (symbols.iter()).any(|s| {
        (symbol.strip_prefix(s.as_str())).is_some_and(|r| r.is_empty() || r.starts_with("_L"))
    })
}

/// The number a call of the float formatter `callee` prints (`None` for other callees).
pub(super) fn number<'a>(env: &Env, callee: &Callee, args: &'a [Operand]) -> Option<&'a Operand> {
    let p = env.formatters.iter().find(|p| p.float == *callee)?;
    args.get(p.at)
}

/// Block `bi` ends in a float formatter call whose number `x` (with fact `f`) is a whole number
/// below 2^53 (and not `-0` where that prints apart): call its twin with `x as i64` instead.
/// Returns whether it did.
pub(super) fn as_integer(env: &Env, func: &mut Function, bi: usize, f: Fact) -> bool {
    let Terminator::Call { callee, args, .. } = &func.blocks[bi].term else {
        return false;
    };
    let Some(p) = env.formatters.iter().find(|p| p.float == *callee) else {
        return false;
    };
    let whole = f.integral && !f.nan && f.lo > -TWO_53 && f.hi < TWO_53;
    if !whole || (p.neg_zero && f.neg_zero) {
        return false;
    }
    let Some(x) = args.get(p.at).cloned() else {
        return false;
    };
    func.locals.push(LocalDecl::new(Ty::I64, None));
    let t = Local(func.locals.len() as u32 - 1);
    let at = func.term_loc(bi);
    push_stmt(
        func,
        bi,
        Stmt::Assign(Place::local(t), Rvalue::Cast(x, Ty::I64)),
        at,
    );
    if let Terminator::Call { callee, args, .. } = &mut func.blocks[bi].term {
        *callee = p.twin.clone();
        args[p.at] = Operand::Copy(Place::local(t));
    }
    true
}
