//! Functions that module constants hold: `const step = pipe(inc, twice)`, `const byAge = by(key)`.
//!
//! A constant's initializer runs once and puts `{ code, env }` into its slot of the module state. A
//! read asks for the block (`_Gmodule_state(slot)`, `_Gmodule_fixed(slot)`) and loads both words, so
//! a call of such a constant went through a pointer out of memory, and what the function's code
//! called in turn (the `f` and `g` it captured) through pointers out of its environment: nothing
//! could be inlined, however small the pieces.
//!
//! Once the initializer has the maker's body inlined, it says what the slot holds: the code is a
//! constant, and so is the code of every function it captured (and the environment of one that
//! captures nothing, which has none). So
//! - a copy of the slot's whole value is a closure of known code ([`Made::code`]), which
//!   `specialize` passes on to the callee it is given to (`rows.sort(byAge)`);
//! - a call of the slot's code with the slot's environment goes to a copy of the code made for the
//!   functions that environment holds (`Specializations::clone_env`), where their calls are direct.
//!   Where no copy is made the call stays as it is;
//! - a call of a function without an environment (`const bump = (b) => …`, an arrow that captures
//!   nothing) is a direct call of its code, as of a declared function.
//!
//! The value in the slot is left as it is, code and all: what tells functions apart by their code
//! (`f.name`, a comparison) sees the one function. The lookup stays too, and with it the error of
//! a constant read before it is initialized.
//!
//! **When a slot is known.** Lowering reaches the block only through its lookups and the state's own
//! functions (`_Gmodule_…`: the initializers, the drop, the copy for an isolate), and through places
//! of the block's type. Before the first round ([`Slots::find`]), every other function is looked
//! through: a slot that one of them writes, or takes the address of for more than reading, may
//! change (a `let`); a block pointer used as a value, there or in an initializer, stops the pass for
//! the program, unless it is given to one of the state's own functions. A function declared here and defined in another object reaches no block (std's
//! objects hold no code that does, docs/internals/design/std-object.md "State of its own"). A slot none of
//! them writes is written by the initializers alone, and is known when they store into it once, a
//! closure with constant code. Running an initializer again (`velt test`, a library's start) stores
//! the same.
//!
//! **When an environment is known.** It is made in the initializer, its pointer goes nowhere but into
//! the slot's value, and the field was stored once, before that. After that only the function's own
//! code reaches the field, so the copy is made only of code that reads it and never writes it, takes
//! its address for reading alone, and hands its environment to nobody (`slot_reads::env_pointers`).
//!
//! This file finds what the slots hold; `slot_reads` changes the functions that read them.

use std::cell::OnceCell;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::vir::{
    AggId, Callee, Const, FuncId, Function, Local, Operand, Place, Program, Proj, Rvalue, Stmt,
    Terminator, Ty,
};

use super::fields::Known;
use super::readonly::ReadOnly;
use crate::away::Away;
use crate::locals::Usage;
use crate::visit::{stmt_places, term_places, PlaceUse};

/// The prefix of the module state's own functions (velt_vir's lower/module_state.rs).
pub(super) const STATE_FUNCTIONS: &str = "_Gmodule_";
/// The initializers: the state's own and the parts of the root file's slots.
const INIT: &str = "_Gmodule_init";
/// The functions that give the block for a slot, which is their only argument.
const LOOKUPS: [&str; 2] = [
    crate::module_state::MODULE_STATE,
    crate::module_state::MODULE_FIXED,
];
/// The copy of the state for a worker's isolate: a program with one is left alone.
const COPY: &str = "_Gmodule_copy";

/// What is known of a program's module state before the rounds.
#[derive(Clone)]
pub(crate) struct Slots {
    pub(super) lookups: Vec<FuncId>,
    inits: Vec<FuncId>,
    /// The type of the block.
    pub(super) block: AggId,
    /// The slots that a function other than the state's own may change.
    written: FxHashSet<u32>,
    /// What the initializers said when they were last read, with their sizes then: read again
    /// only when a round has changed one (an older reading is of the same program, so it holds).
    read: Option<Read>,
}

/// The initializers' sizes when they were read, and what they said.
type Read = (Vec<Size>, Rc<FxHashMap<u32, Made>>);

/// Blocks, statements and locals of a function: another one after a round that changed it.
type Size = (usize, u64, usize);

/// What an initializer put into a slot.
#[derive(Clone)]
pub(super) struct Made {
    /// The type of a function value.
    pub(super) closure: AggId,
    pub(super) code: FuncId,
    /// The functions its environment holds.
    pub(super) env: Option<Known>,
    /// It has no environment: an arrow that captures nothing (`const bump = (b) => …`).
    pub(super) bare: bool,
}

/// `(*p as block).slot…`: the slot and what follows it.
pub(super) fn slot_of(place: &Place, block: AggId) -> Option<(u32, &[Proj])> {
    match place.proj.as_slice() {
        [Proj::Deref(Ty::Agg(a)), Proj::Field(s), rest @ ..] if *a == block => Some((*s, rest)),
        _ => None,
    }
}

/// The slot a call asks a lookup for, and the local that gets the block.
pub(super) fn lookup(term: &Terminator, lookups: &[FuncId]) -> Option<(Local, Option<u32>)> {
    let Terminator::Call {
        callee: Callee::Func(f),
        args,
        dest: Some(dest),
        ..
    } = term
    else {
        return None;
    };
    if !lookups.contains(f) {
        return None;
    }
    let slot = match args.as_slice() {
        [Operand::Const(Const::Int(n), _)] => u32::try_from(n.get()).ok(),
        _ => None,
    };
    Some((dest.local, slot.filter(|_| dest.proj.is_empty())))
}

impl Slots {
    /// Looks through a program that no round has changed yet. `None`: it has no module state, or
    /// one this pass leaves alone.
    pub(crate) fn find(program: &Program) -> Option<Slots> {
        let by_name = |name: &str| {
            (program.funcs.iter())
                .position(|f| f.symbol == name && f.params.len() == 1)
                .map(|i| FuncId(i as u32))
        };
        let lookups: Vec<FuncId> = LOOKUPS.iter().filter_map(|n| by_name(n)).collect();
        if lookups.is_empty() || program.funcs.iter().any(|f| f.symbol == COPY) {
            return None;
        }
        let inits: Vec<FuncId> = (program.funcs.iter().enumerate())
            .filter(|(_, f)| f.symbol.starts_with(INIT) && f.params == [Ty::Ptr] && f.has_body())
            .map(|(i, _)| FuncId(i as u32))
            .collect();
        let block = inits.iter().find_map(|f| {
            let func = program.funcs[f.0 as usize].whole();
            let mut found = None;
            each_place(&func, &mut |p, _| {
                if let (Local(0), Some(Proj::Deref(Ty::Agg(a)))) = (p.local, p.proj.first()) {
                    found.get_or_insert(*a);
                }
            });
            found
        })?;
        let keeps = |f: &FuncId| keeps_block(program, &program.funcs[f.0 as usize].whole());
        if !inits.iter().all(keeps) {
            return None;
        }
        // Asked by few programs: only where a slot's address is taken.
        let ro = OnceCell::new();
        let ro = || ro.get_or_init(|| ReadOnly::of(program, &Away::default()));
        // Every function of the state that gives a pointer gives the block: the lookups, the one
        // of a `workers.process` module, the block's own.
        let givers: Vec<FuncId> = (program.funcs.iter().enumerate())
            .filter(|(_, f)| f.symbol.starts_with(STATE_FUNCTIONS) && f.ret == Ty::Ptr)
            .map(|(i, _)| FuncId(i as u32))
            .collect();
        let mut written = FxHashSet::default();
        for func in &program.funcs {
            if func.symbol.starts_with(STATE_FUNCTIONS) || !func.has_body() {
                continue;
            }
            let func = func.whole();
            if !writes(program, &func, &givers, block, ro, &mut written) {
                return None;
            }
        }
        Some(Slots {
            lookups,
            inits,
            block,
            written,
            read: None,
        })
    }

    /// What the initializers put into the slots, as far as it is known.
    pub(super) fn made(&mut self, program: &Program) -> Rc<FxHashMap<u32, Made>> {
        let size = |f: &FuncId| {
            let func = &program.funcs[f.0 as usize];
            (
                func.blocks.len(),
                crate::inline::cost(func),
                func.locals.len(),
            )
        };
        let sizes: Vec<Size> = self.inits.iter().map(size).collect();
        // One that is put away reads as empty: read it.
        let packed = self
            .inits
            .iter()
            .any(|f| program.funcs[f.0 as usize].is_packed());
        match &self.read {
            Some((then, made)) if *then == sizes && !packed => made.clone(),
            _ => {
                let made = Rc::new(self.read_inits(program));
                self.read = Some((sizes, made.clone()));
                made
            }
        }
    }

    fn read_inits(&self, program: &Program) -> FxHashMap<u32, Made> {
        // Per slot: how often it is stored into, and what the one store says.
        let mut stores: FxHashMap<u32, (u32, Option<Made>)> = FxHashMap::default();
        let mut unknown = FxHashSet::default();
        let signatures = crate::callgraph::signatures(program);
        for init in &self.inits {
            let func = tidy(
                program,
                &signatures,
                &program.funcs[init.0 as usize].whole(),
            );
            for (bi, block) in func.blocks.iter().enumerate() {
                for (si, stmt) in block.stmts.iter().enumerate() {
                    let mut to = None;
                    stmt_places(stmt, &mut |p, how| {
                        if p.local != Local(0) || how == PlaceUse::Read {
                            return;
                        }
                        match slot_of(p, self.block) {
                            Some((slot, [])) if how == PlaceUse::Write => to = Some(slot),
                            Some((slot, _)) => drop(unknown.insert(Some(slot))),
                            None => drop(unknown.insert(None)),
                        }
                    });
                    let Some(slot) = to else { continue };
                    let entry = stores.entry(slot).or_default();
                    entry.0 += 1;
                    entry.1 = stored(&func, (bi, si));
                }
                term_places(&block.term, &mut |p, how| {
                    if p.local == Local(0) && how != PlaceUse::Read {
                        unknown.insert(slot_of(p, self.block).map(|(slot, _)| slot));
                    }
                });
            }
        }
        if unknown.contains(&None) {
            return FxHashMap::default();
        }
        (stores.into_iter())
            .filter(|(slot, (count, _))| {
                *count == 1 && !unknown.contains(&Some(*slot)) && !self.written.contains(slot)
            })
            .filter_map(|(slot, (_, made))| Some((slot, made?)))
            .collect()
    }
}

/// A copy of initializer `func` as the passes of a round leave it when nothing changes any more:
/// where the maker's body has just been inlined, the closure it made is still spread over copies and
/// flags that the round after next would have taken away.
fn tidy(
    program: &Program,
    signatures: &[crate::callgraph::Signature],
    func: &Function,
) -> Function {
    let mut func = func.clone();
    let fold = crate::constfold::Program::of(signatures);
    let aggs = &program.aggs;
    for _ in 0..TIDY_ROUNDS {
        let mut changed = crate::constfold::run(&fold, &mut func);
        changed |= crate::copyprop::run(&mut func);
        changed |= crate::addr_forward::run(aggs, &mut func);
        changed |= crate::sroa::run(aggs, &mut func);
        changed |= crate::dce::run(aggs, &mut func);
        changed |= crate::simplify_cfg::run(&mut func);
        if !changed {
            break;
        }
    }
    func
}

/// How often [`tidy`] goes over an initializer at most.
const TIDY_ROUNDS: usize = 6;

/// Every place `func` mentions, with how it is used.
fn each_place(func: &Function, f: &mut impl FnMut(&Place, PlaceUse)) {
    for block in &func.blocks {
        block.stmts.iter().for_each(|s| stmt_places(s, f));
        term_places(&block.term, f);
    }
}

/// Whether `term` calls one of the state's own functions.
fn own_call(program: &Program, term: &Terminator) -> bool {
    match term {
        Terminator::Call {
            callee: Callee::Func(f),
            ..
        } => program.funcs[f.0 as usize]
            .symbol
            .starts_with(STATE_FUNCTIONS),
        _ => false,
    }
}

/// Whether initializer `func` gives the block it is given to the state's own functions alone
/// (`_Gmodule_ready`), and reaches it only through places.
fn keeps_block(program: &Program, func: &Function) -> bool {
    const BLOCK: Local = Local(0);
    let bare = |p: &Place| p.local == BLOCK && p.proj.is_empty();
    let mut ok = true;
    for block in &func.blocks {
        block
            .stmts
            .iter()
            .for_each(|s| stmt_places(s, &mut |p, _| ok &= !bare(p)));
        let own = own_call(program, &block.term);
        term_places(&block.term, &mut |p, how| {
            ok &= !bare(p) || (own && how == PlaceUse::Read);
        });
    }
    ok
}

/// Notes the slots that `func`, not one of the state's own functions, may change. False: it does
/// something with the block that this pass does not follow.
fn writes<'r>(
    program: &Program,
    func: &Function,
    givers: &[FuncId],
    block: AggId,
    ro: impl Fn() -> &'r ReadOnly,
    written: &mut FxHashSet<u32>,
) -> bool {
    let blocks: FxHashSet<Local> = (func.blocks.iter())
        .filter_map(|b| lookup(&b.term, givers).map(|(l, _)| l))
        .collect();
    if blocks.is_empty() {
        return true;
    }
    let mut ok = true;
    // The locals that hold a slot's address, with the slot.
    let mut addresses: Vec<(Local, u32)> = vec![];
    for b in &func.blocks {
        for stmt in &b.stmts {
            if let Stmt::Assign(dst, Rvalue::AddrOf(p)) = stmt {
                if blocks.contains(&p.local) {
                    match slot_of(p, block) {
                        Some((slot, _)) if dst.proj.is_empty() => addresses.push((dst.local, slot)),
                        Some((slot, _)) => drop(written.insert(slot)),
                        None => ok = false,
                    }
                }
            }
            stmt_places(stmt, &mut |p, how| {
                if blocks.contains(&p.local) {
                    match (slot_of(p, block), how) {
                        (Some(_), PlaceUse::Read | PlaceUse::AddrOf) => {}
                        (Some((slot, _)), PlaceUse::Write) => drop(written.insert(slot)),
                        (None, _) => ok = false,
                    }
                }
            });
        }
        // The block given to one of the state's own functions: the start gives it to the
        // initializers of the root file's slots.
        let own = own_call(program, &b.term);
        term_places(&b.term, &mut |p, how| {
            if blocks.contains(&p.local) {
                match (slot_of(p, block), how) {
                    (Some(_), PlaceUse::Read) => {}
                    (Some((slot, _)), _) => drop(written.insert(slot)),
                    // The lookup's own result.
                    (None, PlaceUse::Write) if p.proj.is_empty() => {}
                    (None, PlaceUse::Read) if p.proj.is_empty() && own => {}
                    (None, _) => ok = false,
                }
            }
        });
    }
    if !addresses.is_empty() {
        let usage = Usage::of(func);
        let locals: Vec<Local> = addresses.iter().map(|(l, _)| *l).collect();
        let read_only = ro().read_only_locals(func, &locals, true);
        for ((l, slot), read_only) in addresses.into_iter().zip(read_only) {
            if !read_only || !usage.is_register(l) || usage.get(l).defs != 1 {
                written.insert(slot);
            }
        }
    }
    ok
}

/// What statement `at` (block, statement) of initializer `func` stores into a slot, if that is a
/// closure with constant code.
fn stored(func: &Function, at: (usize, usize)) -> Option<Made> {
    let Stmt::Assign(_, Rvalue::Aggregate(closure, ops)) = &func.blocks[at.0].stmts[at.1] else {
        return None;
    };
    let [Operand::Const(Const::Func(code), _), env] = ops.as_slice() else {
        return None;
    };
    Some(Made {
        closure: *closure,
        code: *code,
        bare: matches!(env, Operand::Const(Const::Int(n), _) if n.get() == 0),
        env: match env {
            Operand::Copy(p) if p.proj.is_empty() => env_known(func, p.local, at, *closure),
            _ => None,
        },
    })
}

/// The functions in the environment at `env`, which statement `at` of `func` puts into a closure:
/// the fields stored once, before it in its block, with a closure of constant code. `None` when the
/// pointer is used for anything but such stores and that closure.
fn env_known(func: &Function, env: Local, at: (usize, usize), closure: AggId) -> Option<Known> {
    let mut agg = None;
    // Per field: how often it is stored into, and the function of the one store in `at`'s block
    // before it.
    let mut fields: FxHashMap<u32, (u32, Option<Known>)> = FxHashMap::default();
    let mut defs = 0;
    let mut ok = true;
    for (bi, block) in func.blocks.iter().enumerate() {
        for (si, stmt) in block.stmts.iter().enumerate() {
            let mut reads = 0;
            let mut write = None;
            stmt_places(stmt, &mut |p, how| {
                if p.local != env {
                    return;
                }
                match (p.proj.as_slice(), how) {
                    ([], PlaceUse::Read) => reads += 1,
                    ([], PlaceUse::Write) => defs += 1,
                    ([Proj::Deref(Ty::Agg(a)), Proj::Field(f)], PlaceUse::Write)
                        if *agg.get_or_insert(*a) == *a =>
                    {
                        write = Some(*f)
                    }
                    _ => ok = false,
                }
            });
            // Its only use as a value is the closure it goes into.
            ok &= reads == usize::from((bi, si) == at);
            if let (Some(f), Stmt::Assign(_, rv)) = (write, stmt) {
                let entry = fields.entry(f).or_default();
                entry.0 += 1;
                entry.1 = match rv {
                    Rvalue::Aggregate(c, ops) if *c == closure && bi == at.0 && si < at.1 => {
                        match ops.as_slice() {
                            [Operand::Const(code @ Const::Func(_), t), its] => {
                                let mut fields = vec![(0, code.clone(), *t)];
                                // One that captures nothing has no environment, which is known too.
                                if let Operand::Const(none @ Const::Int(_), u) = its {
                                    fields.push((1, none.clone(), *u));
                                }
                                Some(Known {
                                    agg: closure,
                                    fields,
                                    nested: vec![],
                                })
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                };
            }
        }
        term_places(&block.term, &mut |p, _| ok &= p.local != env);
    }
    let mut nested: Vec<(u32, Known)> = (fields.into_iter())
        .filter(|(_, (count, _))| *count == 1)
        .filter_map(|(f, (_, known))| Some((f, known?)))
        .collect();
    nested.sort_by_key(|(f, _)| *f);
    (ok && defs == 1 && !nested.is_empty()).then_some(Known {
        agg: agg?,
        fields: vec![],
        nested,
    })
}
