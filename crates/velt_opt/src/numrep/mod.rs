//! Integer representation of JS numbers (design #525: step 1's int32 slice, step 2's
//! intraprocedural analysis, step 5's local arrays).
//!
//! A JS `number` is a double, so lowering computes it as `f64`. Where the result is provably
//! identical, this pass stores it as an `i32` or `i64` instead:
//! - **Facts** (`fact`, `flow`, `refine`): an interval, integrality, NaN and `-0` for every
//!   numeric local at every point, refined by branch conditions (and through copies of the
//!   compared values) and widened at loop heads. An array's length is at most 2^53 - 3 (enforced
//!   lower still, `velt_vir::MAX_ARRAY_LEN`), and a
//!   parameter every call sets to a constant starts with that constant's facts (`params`).
//!   A counter (`n++` from a whole constant) is bounded by the trip counts of the loops
//!   around its steps (`counter`).
//! - **Simplification** (`simplify`): comparisons and branches the facts decide become
//!   constants and jumps; `trunc`/`floor`/`ceil`/`round` of whole values, `abs` of
//!   non-negative ones, ToInt32 of constants and int32 values and `floatIndex` of whole
//!   indexes need no call; a parameter known to be one constant is that constant.
//! - **Narrowing** (`narrow`, `rewrite`): an `f64` local whose every value is whole, never NaN
//!   and within ±2^53 (where integer arithmetic is exact), and that is never `-0` or only read
//!   where `-0` cannot be told from 0, becomes an `i32` or `i64` local computed with integer
//!   operations (an `i32` that feeds a 64-bit one becomes 64-bit too). `i64` locals holding only
//!   32-bit values become `i32` (step 1). Other reads convert back exactly.
//! - **Integer comparisons** (`int_compare`, last): an integer converted to a double and compared
//!   with a double that is whole and within ±2^53 (an array length) is compared as an integer,
//!   which keeps a loop's trip count computable for LLVM.
//! - **Guarded sums** (`int32`): ToInt32 of a sum the facts cannot bound adds as integers
//!   behind a cheap range check.
//! - **Counters by one** (`step_counter`, after the passes of a release build): a counter in
//!   loops nothing bounds counts in an `i64`, and its reads after them stop at 2^53.
//! - **Arrays** (`arrays`, step 5): the elements of a `number[]` that never leaves the function
//!   have facts too (a fixpoint over its stores); when they are whole, never NaN or `-0` and
//!   within ±2^53, the elements are stored as `i64`, and narrowing reads them as integers.
//!
//! Without the pass the program computes the same values with doubles; the reference
//! interpreter checks that (`tests.rs`, `tests/random.rs`).

mod arrays;
mod counter;
pub(crate) mod dev;
mod fact;
mod flow;
mod int32;
mod int_compare;
mod liveness;
mod loop_depth;
mod narrow;
pub(crate) mod params;
mod print;
mod reads;
mod refine;
mod report;
mod rewrite;
mod simplify;
pub(crate) mod step_counter;

use std::borrow::Cow;

use velt_vir::math::MathOp;
use velt_vir::vir::{
    AggId, AggLayout, Callee, Const, ExternFn, ExternId, Function, Intrinsic, Local, Operand,
    Rvalue, StaticData, Stmt, Terminator, Ty,
};

use crate::locals::Usage;
use crate::visit::rvalue_operands;
use flow::Flow;

pub use report::{Unnarrowed, Why};
pub(crate) use simplify::self_comparisons;

/// std's `xs[i]` with a float `i` (`std/lang/hooks/number.velt`): the one that panics for what is no
/// index, and the one that gives a position no array has. The same for a whole number from 0 up.
const FLOAT_INDEX: [&str; 2] = [
    velt_common::std_hook!(float_index),
    velt_common::std_hook!(float_position),
];

/// The prelude's int32 helpers (`std/prelude/math.velt`), inlined in debug builds too so that
/// `numrep` sees their integer paths.
const INT32_HELPERS: [&str; 1] = [velt_common::std_hook!(mul_to_int32)];

/// Per function: is it (an instance of) one of the prelude functions `names`? Instances made
/// for a caller's location (panic messages) append `_L…` to the symbol.
fn instances_of(funcs: &[Function], names: &[&str]) -> Vec<bool> {
    let bases: Vec<String> = names.iter().map(|n| velt_vir::mangle::mangle(n)).collect();
    funcs
        .iter()
        .map(|f| {
            bases.iter().any(|base| {
                f.symbol == *base
                    || f.symbol
                        .strip_prefix(base.as_str())
                        .is_some_and(|rest| rest.starts_with("_L"))
            })
        })
        .collect()
}

/// Per function: is it one of the int32 helpers that debug builds inline?
pub(crate) fn int32_helpers(funcs: &[Function]) -> Vec<bool> {
    instances_of(funcs, &INT32_HELPERS)
}

/// The arrays' aggregate.
fn array_of(aggs: &[AggLayout]) -> Option<AggId> {
    let at = aggs.iter().position(|a| a.name == velt_vir::ARRAY_AGG_NAME);
    at.map(|i| AggId(i as u32))
}

fn fields_of(agg: &AggLayout) -> Vec<Ty> {
    agg.fields.iter().map(|f| f.0).collect()
}

/// The program-wide names `numrep` recognizes.
pub(crate) struct Env<'p> {
    externs: Cow<'p, [ExternFn]>,
    /// Per function: is it (an instance of) the prelude's `floatIndex`?
    float_index: Vec<bool>,
    /// Per function: is it (an instance of) std's `charCodeAtWide`, `s.charCodeAt(i)` past the
    /// inline ASCII path (`velt_vir` `lower/strings.rs`)?
    char_code_at: Vec<bool>,
    /// The arrays' aggregate: its field 1 is a length, below 2^53.
    pub array: Option<AggId>,
    /// Per aggregate, its field types: the type of a value read from a field.
    field_tys: std::sync::Arc<Vec<Vec<Ty>>>,
    /// Facts about parameters that every call passes a constant (`params`).
    pub params: std::sync::Arc<params::ParamFacts>,
    /// Number formatters and their twins (`print`).
    formatters: Vec<print::Formatter>,
}

impl<'p> Env<'p> {
    /// Look up the helpers in `externs` and `funcs`, the arrays' aggregate in `aggs`, and the
    /// facts about parameters from the calls in `funcs` (`statics` hold function addresses).
    pub fn of(
        externs: &'p [ExternFn],
        funcs: &[Function],
        aggs: &[AggLayout],
        statics: &[StaticData],
    ) -> Env<'p> {
        let params = std::sync::Arc::new(params::of(funcs, statics));
        Env::with_params(externs, funcs, aggs, params)
    }

    /// [`Env::of`] with the parameter facts given (`params::merge`).
    pub fn with_params(
        externs: &'p [ExternFn],
        funcs: &[Function],
        aggs: &[AggLayout],
        params: std::sync::Arc<params::ParamFacts>,
    ) -> Env<'p> {
        let float_index = instances_of(funcs, &FLOAT_INDEX);
        let char_code_at = instances_of(funcs, &[flow::CHAR_CODE_AT]);
        let array = array_of(aggs);
        let field_tys = std::sync::Arc::new(aggs.iter().map(fields_of).collect());
        Env {
            externs: Cow::Borrowed(externs),
            float_index,
            char_code_at,
            array,
            field_tys,
            params,
            formatters: print::pairs(funcs),
        }
    }

    /// The same for a program that has `changed` since, with the parameter facts it has.
    pub fn again(
        &mut self,
        externs: &[ExternFn],
        funcs: &[Function],
        aggs: &[AggLayout],
        changed: &velt_vir::Changed,
    ) {
        // (The first save finds the functions that the pipeline added after its passes.)
        if changed.symbols || self.float_index.len() != funcs.len() {
            let env = Env::with_params(externs, funcs, aggs, self.params.clone());
            *self = Env {
                externs: Cow::Owned(externs.to_vec()),
                ..env
            };
            return;
        }
        debug_assert!(
            self.float_index == instances_of(funcs, &FLOAT_INDEX)
                && self.char_code_at == instances_of(funcs, &[flow::CHAR_CODE_AT]),
            "ICE: a function has another symbol, or is new, and nobody told"
        );
        self.externs = Cow::Owned(externs.to_vec());
        let tys = std::sync::Arc::make_mut(&mut self.field_tys);
        tys.resize(aggs.len(), vec![]);
        for &i in &changed.aggs {
            tys[i] = fields_of(&aggs[i]);
            // The program's first array.
            if self.array.is_none() && aggs[i].name == velt_vir::ARRAY_AGG_NAME {
                self.array = Some(AggId(i as u32));
            }
        }
        debug_assert!(
            self.array == array_of(aggs)
                && self
                    .field_tys
                    .iter()
                    .eq(&aggs.iter().map(fields_of).collect::<Vec<_>>()),
            "ICE: a layout is new, and nobody told"
        );
    }

    /// Of how many functions it knows the names.
    #[cfg(test)]
    pub fn functions(&self) -> usize {
        self.float_index.len()
    }

    /// The same, borrowing nothing of the program.
    pub fn owned(self) -> Env<'static> {
        Env {
            externs: Cow::Owned(self.externs.into_owned()),
            float_index: self.float_index,
            char_code_at: self.char_code_at,
            array: self.array,
            field_tys: self.field_tys,
            params: self.params,
            formatters: self.formatters,
        }
    }

    /// The facts about `func`'s parameters its callers give, spelled out.
    pub fn facts(&self, func: &Function) -> String {
        (self.params.get(&func.symbol)).map_or_else(String::new, |f| format!("{f:?}"))
    }

    /// The twins calls of the formatters among `named` may turn into.
    pub fn twins(&self, named: &[Const]) -> Vec<velt_vir::vir::FuncId> {
        let is_named = |p: &&print::Formatter| match p.float() {
            Callee::Func(f) => named.contains(&Const::Func(*f)),
            Callee::Extern(e) => named.contains(&Const::Extern(*e)),
            Callee::Ptr(_) => false,
        };
        let of = self.formatters.iter().filter(is_named);
        of.filter_map(print::Formatter::twin).collect()
    }

    fn symbol(&self, id: ExternId) -> &str {
        self.externs
            .get(id.0 as usize)
            .map_or("", |e| e.symbol.as_str())
    }

    /// Is `callee` `charCodeAtWide`, or its entry point in the object of positions.velt (a
    /// program that links it calls that instead: `velt_vir::math::CHAR_CODE_AT_ENTRY`)?
    fn is_char_code_at(&self, callee: &Callee) -> bool {
        match callee {
            Callee::Func(f) => self.char_code_at.get(f.0 as usize) == Some(&true),
            Callee::Extern(e) => self.symbol(*e) == velt_vir::math::CHAR_CODE_AT_ENTRY,
            Callee::Ptr(_) => false,
        }
    }

    fn is_float_index(&self, callee: &Callee) -> bool {
        matches!(callee, Callee::Func(f) if self.float_index.get(f.0 as usize) == Some(&true))
    }
}

/// The math operation and its operands, when `rv` is one (`Rvalue::Intrinsic`, the form of a
/// call of its runtime function as a statement).
fn math_rvalue(rv: &Rvalue) -> Option<(MathOp, &[Operand])> {
    match rv {
        Rvalue::Intrinsic(Intrinsic::Math(op), ops) => Some((*op, ops)),
        _ => None,
    }
}

/// Does `simplify` fold the math operation `op` when the facts about its operand allow
/// (rounding, abs, ToInt32)?
fn folds(op: MathOp) -> bool {
    op.rounding().is_some() || matches!(op, MathOp::Abs | MathOp::ToInt32)
}

/// Narrow the number locals of `func`; returns whether anything changed.
pub(crate) fn run(env: &Env, func: &mut Function) -> bool {
    let mut changed = false;
    let (flow, mut elements) = analyse(env, func);
    // The facts of `func` as `analyse` found it, while nothing has changed it: the first
    // narrowing (`arrays::choose` narrows `func` as given before any retyped copy) takes them
    // instead of computing the same `Flow` again.
    let mut unchanged = None;
    if let Some(flow) = flow {
        if simplify::run(env, &flow, func) {
            changed = true;
        } else {
            unchanged = Some(flow);
        }
    }
    let unchanged = std::cell::Cell::new(unchanged);
    if changed {
        crate::simplify_cfg::run(func);
        // Simplifying keeps every value the function stores, so the elements' facts hold
        // while the groups stay the same.
        if !arrays::useful_groups(env, func).same(&elements.groups) {
            elements = analyse(env, func).1;
        }
    }
    changed |= arrays::choose(env, func, &elements, |f| {
        narrow_locals(env, f, &elements, unchanged.take())
    });
    changed |= int32::guarded_sums(func);
    // Last: only the comparisons narrowing left in doubles.
    changed |= int_compare::run(env, func);
    changed
}

/// Narrow the locals of `func` (the plan and rewrite of `run`), its elements' facts `elements`
/// (computed before `arrays` retyped any); returns whether anything changed. `known`: the
/// `Flow` [`analyse`] computed for `func` as it is now (with these elements), if any.
fn narrow_locals(
    env: &Env,
    func: &mut Function,
    elements: &arrays::Elements,
    known: Option<Flow>,
) -> bool {
    let tracked = tracked(env, func, &elements.groups);
    if tracked.is_empty() && !constant_to_int32(func) {
        return false;
    }
    let flow = known.or_else(|| Flow::compute(func, env, &tracked, elements.per_local()));
    let Some(flow) = flow else {
        return false;
    };
    let plan = narrow::plan(env, &flow, func);
    rewrite::apply(func, &plan)
}

/// The `f64` locals of `func` inside loops that stay `f64`, each with the reason
/// (`velt build --report numbers`).
pub(crate) fn unnarrowed(env: &Env, func: &Function) -> Vec<Unnarrowed> {
    match analyse(env, func).0 {
        Some(flow) => report::unnarrowed(env, &flow, func),
        None => vec![],
    }
}

/// Facts for the locals of `func` that matter (`None`: nothing to narrow, or too big), and
/// for the elements of its arrays.
fn analyse(env: &Env, func: &Function) -> (Option<Flow>, arrays::Elements) {
    let groups = arrays::useful_groups(env, func);
    let tracked = tracked(env, func, &groups);
    if tracked.is_empty() && !constant_to_int32(func) {
        return (None, arrays::Elements::unknown(groups));
    }
    let (elements, flow) = arrays::Elements::of(env, func, &tracked, groups);
    let flow = flow.or_else(|| Flow::compute(func, env, &tracked, elements.per_local()));
    (flow, elements)
}

/// Does `func` take ToInt32 of a constant (`simplify` folds it without tracking anything)?
fn constant_to_int32(func: &Function) -> bool {
    func.blocks.iter().flat_map(|b| &b.stmts).any(|s| match s {
        Stmt::Assign(_, rv) => matches!(
            math_rvalue(rv),
            Some((MathOp::ToInt32, [Operand::Const(..)]))
        ),
        _ => false,
    })
}

fn numeric(ty: Ty) -> bool {
    ty.is_int() || ty.is_float() || ty == Ty::Bool
}

/// Register-like `f64` locals, `i64` locals set from 32-bit values, the arguments of the calls
/// `simplify` folds, the values stored into and loaded from the elements of `groups`
/// (`arrays`), and everything flowing into them or compared with them; then the booleans
/// comparing any of these.
fn tracked(env: &Env, func: &Function, groups: &arrays::Groups) -> Vec<Local> {
    tracked_counted(env, func, groups).0
}

/// `tracked`, with the work its walk did (the locals it looked at), for tests of its cost.
fn tracked_counted(env: &Env, func: &Function, groups: &arrays::Groups) -> (Vec<Local>, u64) {
    let usage = Usage::of(func);
    let n = func.locals.len();
    let reg = |l: Local| usage.is_register(l) && numeric(func.locals[l.0 as usize].ty);
    let ty = |l: Local| func.locals[l.0 as usize].ty;
    let mut inputs: Vec<Vec<Local>> = vec![vec![]; n];
    let mut compared: Vec<(Local, Local, Local)> = vec![];
    let mut seeds: Vec<Local> = vec![];
    for s in func.blocks.iter().flat_map(|b| &b.stmts) {
        let Stmt::Assign(d, rv) = s else { continue };
        let mut locals = vec![];
        rvalue_operands(rv, &mut |op| {
            if let Operand::Copy(p) = op {
                if p.proj.is_empty() {
                    locals.push(p.local);
                }
            }
        });
        // The operands of a math operation `simplify` folds, as for the call.
        if math_rvalue(rv).is_some_and(|(op, _)| folds(op)) {
            seeds.extend(locals.iter().copied());
        }
        if !d.proj.is_empty() {
            if groups.of_element(d).is_some() {
                seeds.extend(locals);
            }
            continue;
        }
        if let Rvalue::Use(Operand::Copy(p)) = rv {
            if groups.of_element(p).is_some() {
                seeds.push(d.local);
            }
        }
        if let Rvalue::Binary(op, ..) = rv {
            if flow::is_comparison(*op) {
                match locals[..] {
                    [a, b] => compared.push((d.local, a, b)),
                    [a] => compared.push((d.local, a, a)),
                    _ => {}
                }
                continue;
            }
        }
        let l = d.local;
        if ty(l) == Ty::F64 || (ty(l) == Ty::I64 && int32::from_small_int(func, rv)) {
            seeds.push(l);
        }
        inputs[l.0 as usize].extend(locals);
    }
    for b in &func.blocks {
        if let Terminator::Call { dest: Some(d), .. } = &b.term {
            if d.proj.is_empty() && ty(d.local) == Ty::F64 {
                seeds.push(d.local);
            }
        }
        if let Terminator::Call { callee, args, .. } = &b.term {
            if env.is_float_index(callee) {
                for a in args {
                    if let Operand::Copy(p) = a {
                        seeds.push(p.local);
                    }
                }
            }
        }
    }
    // Per local, the locals it is compared with, so a local reached by the walk visits only its
    // own comparisons (a scan of all of them per local is quadratic: every bounds-checked array
    // read compares its index with the length).
    let mut partners: Vec<Vec<Local>> = vec![vec![]; n];
    for &(_, a, b) in &compared {
        partners[a.0 as usize].push(b);
        if a != b {
            partners[b.0 as usize].push(a);
        }
    }
    let mut in_slice = vec![false; n];
    let mut work: Vec<Local> = seeds.into_iter().filter(|&l| reg(l)).collect();
    let mut walked = 0u64;
    let mut counters_seen = false;
    let counter_cx = counter::Cx::new(func);
    loop {
        while let Some(l) = work.pop() {
            if std::mem::replace(&mut in_slice[l.0 as usize], true) {
                continue;
            }
            let (ins, cmp) = (&inputs[l.0 as usize], &partners[l.0 as usize]);
            walked += (ins.len() + cmp.len()) as u64;
            work.extend(ins.iter().chain(cmp).copied().filter(|&x| reg(x)));
        }
        // A counter's cap needs the trip counts of the loops around it: track what their exit
        // tests compare too (`i < s.length` with an `i64` `i`). Also for an integer counter
        // read as a double (`page[q++]` once `q` is an `i64`: `q as f64` is whole only within
        // the cap).
        let counter = |i: usize| {
            let t = ty(Local(i as u32));
            in_slice[i]
                && (t == Ty::F64 || t.is_int())
                && counter::maybe(&counter_cx, Local(i as u32), true)
        };
        if counters_seen || !(0..n).any(counter) {
            break;
        }
        counters_seen = true;
        walked += compared.len() as u64;
        for &(_, a, b) in &compared {
            work.extend([a, b].into_iter().filter(|&x| reg(x)));
        }
    }
    // Booleans from comparisons of tracked values, so branches on them can be decided.
    for &(c, a, b) in &compared {
        if (in_slice[a.0 as usize] || in_slice[b.0 as usize]) && reg(c) {
            in_slice[c.0 as usize] = true;
        }
    }
    let tracked = (0..n as u32)
        .map(Local)
        .filter(|l| in_slice[l.0 as usize])
        .collect();
    (tracked, walked)
}

/// Narrowing for `program`'s functions, for tests of the whole pass.
#[cfg(test)]
pub(crate) fn run_program(program: &mut velt_vir::vir::Program) -> bool {
    let env = Env::of(
        &program.externs,
        &program.funcs,
        &program.aggs,
        &program.statics,
    );
    let mut changed = false;
    for f in &mut program.funcs {
        changed |= run(&env, f);
    }
    changed
}

#[cfg(test)]
mod arrays_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tracked_tests;
