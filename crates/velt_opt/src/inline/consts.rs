//! The inliner's nested limit in later rounds for calls brought into a loop, and whether a call
//! passes a constant (module docs, #4336).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::vir::{Const, FuncId, Function, Local, Operand, Program, Rvalue, Stmt, Terminator};

use super::{loop_blocks, Budget, State};

/// Whether a call of `callee` with `args` in a loop of `caller` keeps the nested limit in a later
/// round (module docs): calls of `callee` came into the caller's loops with an inlined body, the
/// callee has a loop of its own, and the call passes no constant ([`Consts`], computed once per
/// visit of the caller into `consts`).
pub(super) fn keeps_nested(
    program: &Program,
    state: &mut State,
    budget: &Budget,
    (caller, callee): (FuncId, FuncId),
    args: &[Operand],
    consts: &mut Option<Consts>,
) -> bool {
    if !budget.was_brought(caller, callee) || any_constant(args) {
        return false;
    }
    let ci = callee.0 as usize;
    let has_loop = *(state.has_loop[ci])
        .get_or_insert_with(|| loop_blocks(&program.funcs[ci].whole()).contains(&true));
    has_loop
        && !(consts.get_or_insert_with(|| Consts::of(&program.funcs[caller.0 as usize])))
            .passed(args)
}

/// The arguments of the call ending block `bi` of `func` (none if it ends otherwise).
pub(super) fn call_args(func: &Function, bi: usize) -> &[Operand] {
    match &func.blocks[bi].term {
        Terminator::Call { args, .. } => args,
        _ => &[],
    }
}

/// The locals of a function that hold a constant: those every assignment of which gives them a
/// scalar, a static or a function. A local is assigned a constant by a copy or cast of a constant
/// or of such a local, by its address, or by a value built with a function, a static or only
/// constants as fields (a closure is its function and its environment, a `string` literal its
/// static, its length and 0). A local the function changes in any other way (arithmetic, a call's
/// result, a store into one of its fields) or never assigns (a param) is not one.
///
/// Inlined into a loop, a callee folds its tests of such an argument, or calls a known function
/// directly instead of through a closure: `mapWide(s, true, 97_u8)`, a sort's `mergeRuns` given
/// its comparator. So a call brought into a loop with an inlined body in an earlier round keeps
/// the loop limit when it passes one (`keeps_nested`).
pub(super) struct Consts(FxHashSet<Local>);

impl Consts {
    /// The constant locals of `func`, by a must-analysis: every local it assigns starts as one,
    /// one with an assignment that isn't stops being one, and the locals made from it are then
    /// checked again. Linear in `func`'s statements.
    pub(super) fn of(func: &Function) -> Consts {
        let defs = Defs::of(func);
        let mut not = FxHashSet::<Local>::default();
        let mut work: Vec<Local> = defs.of.keys().copied().collect();
        while let Some(l) = work.pop() {
            if not.contains(&l) || defs.all_const(l, &not) {
                continue;
            }
            not.insert(l);
            work.extend(defs.users.get(&l).into_iter().flatten().copied());
        }
        Consts(defs.of.into_keys().filter(|l| !not.contains(l)).collect())
    }

    /// Whether a call with `args` passes a constant.
    pub(super) fn passed(&self, args: &[Operand]) -> bool {
        (args.iter()).any(|a| constant(a) || own(a).is_some_and(|l| self.0.contains(&l)))
    }
}

/// Whether `args` hold a constant operand, which needs no look at the function.
pub(super) fn any_constant(args: &[Operand]) -> bool {
    args.iter().any(constant)
}

/// A constant operand (`Unit` is no value).
fn constant(o: &Operand) -> bool {
    matches!(o, Operand::Const(c, _) if !matches!(c, Const::Unit))
}

/// The local an operand reads whole.
fn own(o: &Operand) -> Option<Local> {
    match o {
        Operand::Copy(p) if p.proj.is_empty() => Some(p.local),
        _ => None,
    }
}

/// What a local is assigned.
enum Def<'a> {
    /// A copy or cast of the operand, or a value built of these fields.
    Of(&'a [Operand], bool),
    /// The address of a local.
    Addr(Local),
    /// Anything else.
    Other,
}

/// Per local, its assignments in a function, and the locals assigned from it.
struct Defs<'a> {
    of: FxHashMap<Local, Vec<Def<'a>>>,
    users: FxHashMap<Local, Vec<Local>>,
}

impl<'a> Defs<'a> {
    fn of(func: &'a Function) -> Defs<'a> {
        let mut defs = Defs {
            of: FxHashMap::default(),
            users: FxHashMap::default(),
        };
        for b in &func.blocks {
            for s in &b.stmts {
                let Stmt::Assign(p, rv) = s else { continue };
                let def = match rv {
                    _ if !p.proj.is_empty() => Def::Other,
                    Rvalue::Use(o) | Rvalue::Cast(o, _) => Def::Of(std::slice::from_ref(o), false),
                    Rvalue::Aggregate(_, ops) => Def::Of(ops, true),
                    Rvalue::AddrOf(q) => Def::Addr(q.local),
                    _ => Def::Other,
                };
                defs.add(p.local, def);
            }
            if let Terminator::Call { dest: Some(d), .. } = &b.term {
                defs.add(d.local, Def::Other);
            }
        }
        defs
    }

    fn add(&mut self, l: Local, def: Def<'a>) {
        let from: Vec<Local> = match &def {
            Def::Of(ops, _) => ops.iter().filter_map(own).collect(),
            Def::Addr(q) => vec![*q],
            Def::Other => vec![],
        };
        for m in from {
            self.users.entry(m).or_default().push(l);
        }
        self.of.entry(l).or_default().push(def);
    }

    /// Whether every assignment of `l` gives it a constant, with the locals in `not` none.
    fn all_const(&self, l: Local, not: &FxHashSet<Local>) -> bool {
        let is = |o: &Operand| {
            constant(o) || own(o).is_some_and(|m| self.of.contains_key(&m) && !not.contains(&m))
        };
        let known = |o: &Operand| {
            matches!(
                o,
                Operand::Const(Const::Func(_) | Const::Extern(_) | Const::Static(_), _)
            )
        };
        (self.of.get(&l).into_iter().flatten()).all(|d| match d {
            Def::Of(ops, false) => ops.iter().all(is),
            Def::Of(ops, true) => ops.iter().any(known) || ops.iter().all(is),
            Def::Addr(q) => self.of.contains_key(q) && !not.contains(q),
            Def::Other => false,
        })
    }
}
