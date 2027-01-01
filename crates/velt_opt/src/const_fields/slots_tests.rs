//! Unit tests of the functions that module constants hold (`slots`, `slot_reads`) on hand-built VIR.

use super::tests::run;
use super::*;
use crate::interp::{Host, Interp, Memory, Trap};
use crate::testkit::builder::*;
use crate::testkit::validate::assert_valid;
use velt_vir::vir::{
    AggId, BinOp, Callee, Const, ExternFn, ExternId, FuncId, Function, Local, Operand, Place, Proj,
    Rvalue, Stmt, Terminator, Ty,
};

/// What a program of [`program`] does beside the plain case.
#[derive(Clone, Copy, PartialEq)]
enum With {
    Nothing,
    /// `main` stores another function into the slot: a `let`.
    SlotAssigned,
    /// The initializer stores into the slot twice.
    StoredTwice,
    /// The function in the slot replaces the function it captured.
    CaptureAssigned,
    /// The function in the slot hands its environment to another function.
    EnvHandedOn,
    /// The function in the slot keeps its environment's address in a variable.
    EnvCopied,
    /// The initializer hands the environment to another function too.
    EnvKnownElsewhere,
    /// The initializer hands the state's block to another function.
    BlockHandedOn,
    /// The slot holds a function without an environment: `const inc = (x) => x + 1`.
    Bare,
    /// The captured function has an environment of its own.
    CaptureWithEnv,
}

/// `(*p as agg).path…`
fn through(p: Local, agg: AggId, path: &[u32]) -> Place {
    Place {
        local: p,
        proj: std::iter::once(Proj::Deref(Ty::Agg(agg)))
            .chain(path.iter().map(|f| Proj::Field(*f)))
            .collect(),
    }
}

fn func(f: FuncId) -> Operand {
    Operand::Const(Const::Func(f), Ty::Ptr)
}

/// A host that gives each extern a block of memory of its own, the same at every call: the module
/// state's block and an environment's, which the program under test writes.
#[derive(Default)]
struct Blocks(Vec<(String, u64)>);

impl Host for Blocks {
    fn call(&mut self, ext: &ExternFn, _: &[u64], mem: &mut Memory) -> Result<u64, Trap> {
        if let Some((_, at)) = self.0.iter().find(|(name, _)| *name == ext.symbol) {
            return Ok(*at);
        }
        let at = mem.alloc_heap(64, 8)?;
        self.0.push((ext.symbol.clone(), at));
        Ok(at)
    }
}

/// An extern that gives the address of a block of memory ([`Blocks`]).
fn memory(pb: &mut ProgramBuilder, name: &str) -> ExternId {
    pb.ext(name, &[], Ty::Ptr, false)
}

/// `const twice = wrap(inc)`: slot 0 of the module state holds `{ wrapper, env }`, and the
/// environment the function `inc`, which `wrapper(env, x)` calls: `2 * inc(x)`. `main(n)` starts
/// the state and calls the constant with `n`.
fn program(with: With) -> Program {
    let mut pb = ProgramBuilder::new();
    let clo = pb.agg("closure", 16, 8, &[(Ty::Ptr, 0), (Ty::Ptr, 8)]);
    let state = pb.agg("state", 32, 8, &[(Ty::Agg(clo), 0), (Ty::Agg(clo), 16)]);
    let header = [
        (Ty::Ptr, 0),
        (Ty::Ptr, 8),
        (Ty::Ptr, 16),
        (Ty::Agg(clo), 24),
    ];
    let env_agg = pb.agg("env", 40, 8, &header);
    let block_memory = memory(&mut pb, "block_memory");
    let env_memory = memory(&mut pb, "env_memory");
    let none = || int(0, Ty::Ptr);

    let mut step = |name: &str, by: i128| {
        let mut fb = FuncBuilder::internal(name, &[Ty::Ptr, Ty::I64], Ty::I64);
        let r = fb.local(Ty::I64);
        let b = fb.block();
        let x = copy_local(fb.param(1));
        fb.assign(b, r, bin(BinOp::Add, x, int(by, Ty::I64)));
        fb.ret(b, copy_local(r));
        pb.add(fb.finish())
    };
    let (inc, dec) = (step("inc", 1), step("dec", -1));

    let mut fb = FuncBuilder::internal("keeps", &[Ty::Ptr], Ty::Unit);
    let b = fb.block();
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let keeps = pb.add(fb.finish());

    let mut fb = FuncBuilder::internal("wrapper", &[Ty::Ptr, Ty::I64], Ty::I64);
    let (env, x) = (fb.param(0), fb.param(1));
    let (held, code, its, y, r) = (
        fb.local(Ty::Ptr),
        fb.local(Ty::Ptr),
        fb.local(Ty::Ptr),
        fb.local(Ty::I64),
        fb.local(Ty::I64),
    );
    let b = fb.block();
    fb.assign(b, held, Rvalue::AddrOf(through(env, env_agg, &[3])));
    fb.assign(b, code, Rvalue::Use(copy_place(through(held, clo, &[0]))));
    fb.assign(b, its, Rvalue::Use(copy_place(through(held, clo, &[1]))));
    let callee = Callee::ptr(copy_local(code), vec![Ty::Ptr, Ty::I64], Ty::I64);
    let mut b = fb.call(b, callee, vec![copy_local(its), copy_local(x)], Some(y));
    if with == With::CaptureAssigned {
        let other = Rvalue::Aggregate(clo, vec![func(dec), none()]);
        fb.push(b, Stmt::Assign(through(env, env_agg, &[3]), other));
    }
    if with == With::EnvCopied {
        let kept = fb.local(Ty::Ptr);
        fb.assign(b, kept, Rvalue::Use(copy_local(env)));
    }
    if with == With::EnvHandedOn {
        b = fb.call(b, Callee::Func(keeps), vec![copy_local(env)], None);
    }
    fb.assign(b, r, bin(BinOp::Mul, copy_local(y), int(2, Ty::I64)));
    fb.ret(b, copy_local(r));
    let wrapper = pb.add(fb.finish());

    let mut fb = FuncBuilder::internal("_Gmodule_state", &[Ty::U64], Ty::Ptr);
    let at = fb.local(Ty::Ptr);
    let b = fb.block();
    let b = fb.call(b, Callee::Extern(block_memory), vec![], Some(at));
    fb.ret(b, copy_local(at));
    let lookup = pb.add(fb.finish());

    let mut fb = FuncBuilder::internal("_Gmodule_init", &[Ty::Ptr], Ty::Unit);
    let block = fb.param(0);
    let (raw, env) = (fb.local(Ty::Ptr), fb.local(Ty::Ptr));
    let b = fb.block();
    let mut b = fb.call(b, Callee::Extern(env_memory), vec![], Some(raw));
    fb.assign(b, env, bin(BinOp::PtrAdd, copy_local(raw), int(8, Ty::I64)));
    let captured = match with {
        With::CaptureWithEnv => vec![func(inc), copy_local(raw)],
        _ => vec![func(inc), none()],
    };
    let captured = Rvalue::Aggregate(clo, captured);
    fb.push(b, Stmt::Assign(through(env, env_agg, &[3]), captured));
    let made = match with {
        With::Bare => Rvalue::Aggregate(clo, vec![func(inc), none()]),
        _ => Rvalue::Aggregate(clo, vec![func(wrapper), copy_local(env)]),
    };
    fb.push(b, Stmt::Assign(through(block, state, &[0]), made.clone()));
    if with == With::StoredTwice {
        fb.push(b, Stmt::Assign(through(block, state, &[0]), made));
    }
    if with == With::BlockHandedOn {
        b = fb.call(b, Callee::Func(keeps), vec![copy_local(block)], None);
    }
    if with == With::EnvKnownElsewhere {
        b = fb.call(b, Callee::Func(keeps), vec![copy_local(env)], None);
    }
    fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
    let init = pb.add(fb.finish());

    let mut fb = FuncBuilder::export("main", &[Ty::I64], Ty::I64);
    let n = fb.param(0);
    let (start, block, code, env, r) = (
        fb.local(Ty::Ptr),
        fb.local(Ty::Ptr),
        fb.local(Ty::Ptr),
        fb.local(Ty::Ptr),
        fb.local(Ty::I64),
    );
    let b = fb.block();
    // The start gives the block to the initializer, as that of a file with statements does.
    let b = fb.call(b, Callee::Func(lookup), vec![int(0, Ty::U64)], Some(start));
    let b = fb.call(b, Callee::Func(init), vec![copy_local(start)], None);
    let b = fb.call(b, Callee::Func(lookup), vec![int(0, Ty::U64)], Some(block));
    if with == With::SlotAssigned {
        let other = Rvalue::Aggregate(clo, vec![func(dec), none()]);
        fb.push(b, Stmt::Assign(through(block, state, &[0]), other));
    }
    fb.assign(
        b,
        code,
        Rvalue::Use(copy_place(through(block, state, &[0, 0]))),
    );
    fb.assign(
        b,
        env,
        Rvalue::Use(copy_place(through(block, state, &[0, 1]))),
    );
    let callee = Callee::ptr(copy_local(code), vec![Ty::Ptr, Ty::I64], Ty::I64);
    let b = fb.call(b, callee, vec![copy_local(env), copy_local(n)], Some(r));
    fb.ret(b, copy_local(r));
    pb.add(fb.finish());
    pb.finish()
}

fn run_main(p: &Program, n: u64) -> u64 {
    let mut interp = Interp::new(p, Blocks::default());
    interp.call_symbol("main", &[n]).expect("program runs")
}

fn named<'p>(p: &'p Program, name: &str) -> &'p Function {
    (p.funcs.iter())
        .find(|f| f.symbol == name)
        .expect("the function")
}

/// The symbol of the function `f` calls with `n`: its last call. `None`: through a pointer.
fn called<'p>(p: &'p Program, f: &Function) -> Option<&'p str> {
    let last = f.blocks.iter().rev().find_map(|b| match &b.term {
        Terminator::Call { callee, .. } => Some(callee),
        _ => None,
    });
    match last.expect("a call") {
        Callee::Func(id) => Some(p.funcs[id.0 as usize].symbol.as_str()),
        _ => None,
    }
}

/// [`program`] after the pass and `constfold`, with the slots looked through first; its results are
/// those of the program as written.
fn optimized(with: With) -> Program {
    let original = program(with);
    let mut p = original.clone();
    let mut specs = Specializations::default();
    specs.note_slots(&p);
    run(&mut p, &mut specs);
    let signatures = crate::callgraph::signatures(&p);
    let fold = crate::constfold::Program::of(&signatures);
    for f in p.funcs.iter_mut().filter(|f| f.has_body()) {
        crate::constfold::run(&fold, f);
    }
    assert_valid(&p);
    // A second run makes no second copy.
    let count = p.funcs.len();
    run(&mut p, &mut specs);
    assert_eq!(p.funcs.len(), count);
    for n in [0, 1, 20] {
        assert_eq!(run_main(&original, n), run_main(&p, n), "main({n})");
    }
    p
}

#[test]
fn a_constant_s_function_and_what_it_captured_are_called_directly() {
    let original = program(With::Nothing);
    assert_eq!(run_main(&original, 20), 42);
    let p = optimized(With::Nothing);
    let copy = called(&p, named(&p, "main")).expect("a direct call");
    assert!(copy.starts_with("wrapper$made"), "{copy}");
    assert_eq!(called(&p, named(&p, copy)), Some("inc"));
    // The function in the slot is the one it was.
    assert_eq!(called(&p, named(&p, "wrapper")), None);
    assert!(
        p.funcs
            .iter()
            .filter(|f| f.symbol.contains("$made"))
            .count()
            == 1
    );
}

#[test]
fn a_slot_that_another_function_stores_into_is_read_as_before() {
    let p = optimized(With::SlotAssigned);
    assert_eq!(called(&p, named(&p, "main")), None);
    assert!(!p.funcs.iter().any(|f| f.symbol.contains("$made")));
}

#[test]
fn a_slot_stored_into_twice_is_read_as_before() {
    let p = optimized(With::StoredTwice);
    assert_eq!(called(&p, named(&p, "main")), None);
}

/// Nothing is called through an environment it doesn't have: no copy is needed.
#[test]
fn a_function_without_an_environment_is_called_directly() {
    let p = optimized(With::Bare);
    assert_eq!(called(&p, named(&p, "main")), Some("inc"));
    assert!(!p.funcs.iter().any(|f| f.symbol.contains("$made")));
}

/// Which constants get the copies a budget allows is no chance: those a loop calls, then those
/// called from the most places, then as they stand in the source.
#[test]
fn copies_go_to_loops_first_then_to_the_most_called_then_in_source_order() {
    let wanted = [
        (7, (false, 1)),
        (2, (false, 3)),
        (9, (true, 1)),
        (4, (false, 3)),
        (1, (false, 1)),
        (5, (true, 2)),
    ];
    let order = super::slot_reads::in_order(wanted.into_iter().collect());
    assert_eq!(order, [5, 9, 2, 4, 1, 7]);
}

/// Whoever has the block may store into any slot.
#[test]
fn a_block_handed_on_by_an_initializer_stops_the_pass() {
    let p = optimized(With::BlockHandedOn);
    assert_eq!(called(&p, named(&p, "main")), None);
}

/// No copy, so the call stays as it is.
#[test]
fn a_function_that_may_change_what_it_captured_gets_no_copy() {
    for with in [
        With::CaptureAssigned,
        With::EnvHandedOn,
        With::EnvCopied,
        With::EnvKnownElsewhere,
    ] {
        let p = optimized(with);
        assert_eq!(called(&p, named(&p, "main")), None);
        assert!(!p.funcs.iter().any(|f| f.symbol.contains("$made")));
    }
}

/// The code of a captured function is known whatever its environment, which is read as before.
#[test]
fn a_captured_function_with_an_environment_is_called_directly_with_it() {
    let p = optimized(With::CaptureWithEnv);
    let copy = called(&p, named(&p, "main")).expect("a direct call");
    assert!(copy.starts_with("wrapper$made"), "{copy}");
    assert_eq!(called(&p, named(&p, copy)), Some("inc"));
    let reads_its_environment =
        |s: &Stmt| matches!(s, Stmt::Assign(_, Rvalue::Use(Operand::Copy(p))) if p.proj.len() == 2);
    let stmts = named(&p, copy).blocks.iter().flat_map(|b| &b.stmts);
    assert_eq!(stmts.filter(|s| reads_its_environment(s)).count(), 1);
}

/// Without the look through the program before the rounds, nothing is known of the slots.
#[test]
fn nothing_changes_where_the_slots_were_not_looked_through() {
    let mut p = program(With::Nothing);
    let before = p.to_string();
    assert!(!run(&mut p, &mut Specializations::default()));
    assert_eq!(p.to_string(), before);
}
