//! The spans of random functions, held against what a slot has to promise on every path: it has
//! started where the local is accessed, and nothing starts or ends it between a write and a read of
//! what was written.

use super::{Lives, Spans};
use crate::vir::{
    self, BasicBlock, BlockId, Callee, Const, FuncId, Linkage, Local, LocalDecl, Operand, Place,
    Program, Proj, Rvalue, Stmt, Terminator, Ty, STR_AGG,
};

const S: Ty = Ty::Agg(STR_AGG);
/// The aggregate locals of a test's function, a pointer to each after them, then a number.
const AGGS: u32 = 3;
const NUMBER: u32 = 2 * AGGS;
const LOCALS: u32 = NUMBER + 1;

/// A generator of its own: the same functions on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) % u64::from(n)) as u32
    }
}

fn copy(l: u32) -> Operand {
    Operand::Copy(Place::local(Local(l)))
}

fn number(n: i128) -> Operand {
    Operand::Const(Const::Int(n), Ty::U64)
}

fn field(l: u32) -> Place {
    Place {
        local: Local(l),
        proj: vec![Proj::Field(0)],
    }
}

/// `mk(ret.out)`, which writes a string through its pointer, and `take(s)`, which borrows one.
fn program() -> Program {
    let callee = |name: &str| {
        let mut f = vir::Function::new(name.into(), vec![Ty::Ptr], Ty::Unit, Linkage::Internal);
        f.locals = vec![LocalDecl::new(Ty::Ptr, Some(name.into()))];
        f.blocks = vec![BasicBlock {
            stmts: vec![],
            term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
        }];
        f
    };
    Program {
        funcs: vec![callee("ret.out"), callee("s")],
        ..Default::default()
    }
}

/// A function of a few blocks that write, read and point to its aggregates at random.
fn function(r: &mut Random) -> vir::Function {
    let mut f = vir::Function::new("f".into(), vec![], Ty::Unit, Linkage::Internal);
    f.locals = (0..LOCALS)
        .map(|i| {
            let ty = match i {
                _ if i < AGGS => S,
                NUMBER => Ty::U64,
                _ => Ty::Ptr,
            };
            LocalDecl::new(ty, None)
        })
        .collect();
    let blocks = 2 + r.below(6);
    for _ in 0..blocks {
        let mut stmts = vec![];
        // The pointers are the same everywhere, and some block may be the first.
        for _ in 0..r.below(5) {
            let a = r.below(AGGS);
            stmts.push(match r.below(5) {
                0 => Stmt::Assign(
                    Place::local(Local(a)),
                    Rvalue::Aggregate(STR_AGG, vec![number(1), number(2), number(3)]),
                ),
                1 => Stmt::Assign(field(a), Rvalue::Use(number(4))),
                2 => Stmt::Assign(
                    Place::local(Local(NUMBER)),
                    Rvalue::Use(Operand::Copy(field(a))),
                ),
                3 => Stmt::Assign(
                    Place::local(Local(AGGS + a)),
                    Rvalue::AddrOf(Place::local(Local(a))),
                ),
                _ => Stmt::Assign(Place::local(Local(a)), Rvalue::Use(copy(r.below(AGGS)))),
            });
        }
        let to = |r: &mut Random| BlockId(r.below(blocks));
        let term = match r.below(6) {
            0 => Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
            1 => Terminator::Goto(to(r)),
            2 | 3 => Terminator::Call {
                callee: Callee::Func(FuncId(r.below(2))),
                args: vec![copy(AGGS + r.below(AGGS))],
                dest: None,
                next: to(r),
                unwind: (r.below(2) == 0).then(|| to(r)),
            },
            _ => Terminator::Branch {
                cond: copy(NUMBER),
                then: to(r),
                els: to(r),
            },
        };
        f.blocks.push(BasicBlock { stmts, term });
    }
    f
}

/// What a walk knows of one aggregate's slot.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Slot {
    /// Not started, or ended.
    Out,
    /// Started, with what was written since, if anything was.
    In { written: bool },
}

/// One access on a walk: is the slot in, and is what it reads still there? `lost`: a value was written
/// before, and the slot started or ended since.
fn step(slot: &mut Slot, lost: &mut bool, reads: bool, writes: Option<bool>) -> Result<(), String> {
    let Slot::In { written } = slot else {
        return Err("accessed outside its span".into());
    };
    if reads && *lost {
        return Err("read after its value went".into());
    }
    if let Some(whole) = writes {
        *written = true;
        *lost &= !whole;
    }
    Ok(())
}

/// Walks a random path through `f`, whose slots start and end as `spans` says.
fn walk(f: &vir::Function, spans: &Spans, r: &mut Random) -> Result<(), String> {
    let mut slots = [Slot::Out; AGGS as usize];
    let mut lost = [false; AGGS as usize];
    for &l in &spans.entry {
        slots[l as usize] = Slot::In { written: false };
    }
    let given = [0, 1, 2].map(|a| {
        (f.blocks.iter().flat_map(|b| &b.stmts))
            .any(|s| matches!(s, Stmt::Assign(d, Rvalue::AddrOf(_)) if d.local.0 == AGGS + a))
    });
    let mut b = 0u32;
    let mut way = vec![];
    for _ in 0..40 {
        way.push(b);
        let block = &f.blocks[b as usize];
        for si in 0..=block.stmts.len() {
            let at = (b, si as u32);
            for &l in spans.ends.get(&at).into_iter().flatten() {
                let l = l as usize;
                if let Slot::In { written: true } = slots[l] {
                    lost[l] = true;
                }
                slots[l] = Slot::Out;
            }
            for &l in spans.starts.get(&at).into_iter().flatten() {
                let l = l as usize;
                if let Slot::In { written: true } = slots[l] {
                    lost[l] = true;
                }
                slots[l] = Slot::In { written: false };
            }
            let mut access = |l: u32, reads: bool, writes: Option<bool>| {
                let l = l as usize;
                step(&mut slots[l], &mut lost[l], reads, writes)
                    .map_err(|e| format!("_{l} at bb{b}:{si}: {e}, by {way:?}"))
            };
            match block.stmts.get(si) {
                Some(Stmt::Assign(d, rv)) => {
                    match rv {
                        Rvalue::Use(Operand::Copy(p)) if p.local.0 < AGGS => {
                            access(p.local.0, true, None)?
                        }
                        _ => {}
                    }
                    if d.local.0 < AGGS {
                        access(d.local.0, false, Some(d.proj.is_empty()))?;
                    }
                }
                Some(_) => {}
                None => {
                    if let Terminator::Call { callee, args, .. } = &block.term {
                        let Operand::Copy(p) = &args[0] else {
                            unreachable!()
                        };
                        // A pointer is only ever given the address of its one aggregate, if any.
                        let a = p.local.0 - AGGS;
                        if given[a as usize] {
                            match callee {
                                Callee::Func(FuncId(0)) => access(a, false, Some(true))?,
                                _ => access(a, true, Some(false))?,
                            }
                        }
                    }
                }
            }
        }
        b = match &block.term {
            Terminator::Goto(n) => n.0,
            Terminator::Branch { then, els, .. } => [then.0, els.0][r.below(2) as usize],
            Terminator::Call { next, unwind, .. } => match unwind {
                Some(pad) if r.below(3) == 0 => pad.0,
                _ => next.0,
            },
            _ => return Ok(()),
        };
    }
    Ok(())
}

fn shown(f: &vir::Function) -> String {
    let mut out = String::new();
    for (i, b) in f.blocks.iter().enumerate() {
        out += &format!("bb{i}:\n");
        for s in &b.stmts {
            out += &format!("  {s}\n");
        }
        out += &format!("  {:?}\n", b.term);
    }
    out
}

fn spans(program: &Program, f: &vir::Function) -> Spans {
    let memory: Vec<bool> = f
        .locals
        .iter()
        .map(|l| matches!(l.ty, Ty::Agg(_)))
        .collect();
    Lives::new(program, f, &memory, &memory).spans()
}

#[test]
fn slots_hold_what_is_read_on_every_path() {
    let program = program();
    let mut r = Random(0x9e37_79b9_7f4a_7c15);
    let mut marked = 0;
    for n in 0..20_000 {
        let f = function(&mut r);
        let s = spans(&program, &f);
        marked += s.starts.values().map(Vec::len).sum::<usize>();
        for _ in 0..12 {
            if let Err(e) = walk(&f, &s, &mut r) {
                panic!("function {n}: {e}\n{}{s:?}", shown(&f));
            }
        }
    }
    assert!(marked > 20_000, "only {marked} slots started");
}

/// Of a local not asked about, as a parameter is, nothing is said: its value was there before.
#[test]
fn only_those_asked_about_have_spans() {
    let program = program();
    let mut f = vir::Function::new("f".into(), vec![S], Ty::Unit, Linkage::Internal);
    f.locals.push(LocalDecl::new(S, None));
    f.blocks = vec![BasicBlock {
        stmts: vec![Stmt::Assign(Place::local(Local(1)), Rvalue::Use(copy(0)))],
        term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
    }];
    let s = Lives::new(&program, &f, &[true, true], &[false, true]).spans();
    let at = |m: &rustc_hash::FxHashMap<(u32, u32), Vec<u32>>| -> Vec<((u32, u32), Vec<u32>)> {
        m.iter().map(|(k, v)| (*k, v.clone())).collect()
    };
    assert_eq!(at(&s.starts), [((0, 0), vec![1])]);
    assert_eq!(at(&s.ends), [((0, 1), vec![1])]);
}
