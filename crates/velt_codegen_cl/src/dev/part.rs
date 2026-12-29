//! The part of a program a hot swap compiles: the functions it defines, and what their code
//! names (functions by signature, statics with what they point at, externs), numbered anew. A
//! save changes a few functions of tens of thousands, and declaring the others in the version's
//! module took longer than compiling the few.

use rustc_hash::FxHashMap;

use velt_vir::vir::{
    AggId, AggLayout, Callee, Const, ExternId, FuncId, Function, Operand, Place, Program, Proj,
    Rvalue, StaticId, Stmt, Terminator, Ty,
};

/// The size of a layout that is not in a part, which no code of it asks for (`abi::aggregate`).
pub(crate) const LEFT_OUT: u32 = u32::MAX;

/// A part of a program, a program of its own whose undefined functions have no body.
pub(crate) struct Part {
    pub program: Program,
    /// By static index of the whole program, the part's.
    pub statics: FxHashMap<usize, usize>,
}

/// The part of `program` that defines the functions `defined`, by index in order.
pub(crate) fn of(program: &Program, defined: &[usize]) -> Part {
    let mut part = Builder {
        whole: program,
        funcs: Numbers::default(),
        statics: Numbers::default(),
        externs: Numbers::default(),
    };
    defined.iter().for_each(|&i| {
        part.funcs.of(i as u32);
    });
    let mut funcs: Vec<Function> = (defined.iter())
        .map(|&i| {
            let mut f = program.funcs[i].whole().into_owned();
            for_each_id(&mut f, &mut |id| part.renumber(id));
            f
        })
        .collect();
    // Numbering a static may bring more of everything: its targets.
    let mut statics = vec![];
    while let Some(&i) = part.statics.order.get(statics.len()) {
        let mut data = program.statics[i as usize].clone();
        for (_, target) in &mut data.relocs {
            part.renumber(target);
        }
        statics.push(data);
    }
    let named = part.funcs.order[funcs.len()..].iter();
    funcs.extend(named.map(|&i| signature(&program.funcs[i as usize])));
    let externs = (part.externs.order.iter())
        .map(|&i| program.externs[i as usize].clone())
        .collect();
    let index = (part.statics.order.iter().enumerate())
        .map(|(new, &old)| (old as usize, new))
        .collect();
    // Types keep their numbers: every one of them is in the code.
    let aggs = layouts(&program.aggs, &funcs);
    Part {
        program: Program {
            aggs,
            funcs,
            externs,
            statics,
            files: program.files.clone(),
            debug_types: vec![],
        },
        statics: index,
    }
}

/// `all`, in which those no function of `funcs` names, itself or in what it names, are [`LEFT_OUT`]: a
/// program has tens of thousands, and their copies took longer than compiling the few.
fn layouts(all: &[AggLayout], funcs: &[Function]) -> Vec<AggLayout> {
    let blank = || AggLayout {
        name: String::new(),
        size: LEFT_OUT,
        align: 1,
        fields: vec![],
    };
    let mut out: Vec<AggLayout> = all.iter().map(|_| blank()).collect();
    let mut work: Vec<AggId> = vec![velt_vir::vir::STR_AGG];
    funcs.iter().for_each(|f| types(f, &mut |id| work.push(id)));
    while let Some(id) = work.pop() {
        let i = id.0 as usize;
        // (An id the program doesn't have is the backend's to report.)
        let Some(layout) = all.get(i).filter(|_| out[i].size == LEFT_OUT) else {
            continue;
        };
        out[i] = layout.clone();
        work.extend(layout.fields.iter().filter_map(|(t, _)| agg(*t)));
    }
    out
}

fn agg(t: Ty) -> Option<AggId> {
    match t {
        Ty::Agg(id) => Some(id),
        _ => None,
    }
}

/// Calls `visit` with every aggregate `f`'s signature and code name.
fn types(f: &Function, visit: &mut impl FnMut(AggId)) {
    let held = f.params.iter().chain([&f.ret]).copied();
    let held = held.chain(f.locals.iter().map(|l| l.ty));
    held.filter_map(agg).for_each(&mut *visit);
    for block in &f.blocks {
        for stmt in &block.stmts {
            match stmt {
                Stmt::Assign(to, rv) => {
                    place(to, visit);
                    match rv {
                        Rvalue::Use(a) | Rvalue::Unary(_, a) => operand(a, visit),
                        Rvalue::Cast(a, t) => {
                            operand(a, visit);
                            agg(*t).into_iter().for_each(&mut *visit);
                        }
                        Rvalue::Binary(_, a, b) => [a, b].iter().for_each(|o| operand(o, visit)),
                        Rvalue::Aggregate(id, ops) => {
                            visit(*id);
                            ops.iter().for_each(|o| operand(o, visit));
                        }
                        Rvalue::Intrinsic(_, ops) => ops.iter().for_each(|o| operand(o, visit)),
                        Rvalue::AddrOf(p) => place(p, visit),
                    }
                }
                Stmt::MemCopy { dst, src, .. } => {
                    [dst, src].iter().for_each(|o| operand(o, visit));
                }
                Stmt::MemCopyDyn { dst, src, len, .. } => {
                    [dst, src, len].iter().for_each(|o| operand(o, visit));
                }
                Stmt::MemSet { dst, byte, len } => {
                    [dst, byte, len].iter().for_each(|o| operand(o, visit));
                }
                Stmt::Nop => {}
            }
        }
        match &block.term {
            Terminator::Branch { cond: op, .. }
            | Terminator::Switch { value: op, .. }
            | Terminator::Return(op) => operand(op, visit),
            Terminator::Call {
                callee, args, dest, ..
            } => {
                if let Callee::Ptr(through) = callee {
                    operand(&through.target, visit);
                }
                args.iter().for_each(|o| operand(o, visit));
                dest.iter().for_each(|p| place(p, visit));
            }
            Terminator::Goto(_) | Terminator::Unreachable => {}
        }
    }
}

fn operand(op: &Operand, visit: &mut impl FnMut(AggId)) {
    match op {
        Operand::Copy(p) => place(p, visit),
        Operand::Const(_, t) => agg(*t).into_iter().for_each(visit),
    }
}

fn place(p: &Place, visit: &mut impl FnMut(AggId)) {
    for proj in &p.proj {
        match proj {
            Proj::Deref(t) => agg(*t).into_iter().for_each(&mut *visit),
            Proj::Cast(id) => visit(*id),
            Proj::Field(_) => {}
        }
    }
}

/// `f` as code that names it sees it: without its body.
fn signature(f: &Function) -> Function {
    let mut out = Function::new(f.symbol.clone(), f.params.clone(), f.ret, f.linkage);
    out.param_attrs = f.param_attrs.clone();
    out.is_poll = f.is_poll;
    out.target = f.target;
    out.cold = f.cold;
    out.rare = f.rare;
    out.keeps_registers = f.keeps_registers;
    out.stops_unwind = f.stops_unwind;
    out.called_by_name = f.called_by_name;
    out.c_abi = f.c_abi.clone();
    out
}

/// New numbers for old ones, in the order they are first asked for.
#[derive(Default)]
struct Numbers {
    new: FxHashMap<u32, u32>,
    order: Vec<u32>,
}

impl Numbers {
    fn of(&mut self, old: u32) -> u32 {
        *self.new.entry(old).or_insert_with(|| {
            self.order.push(old);
            self.order.len() as u32 - 1
        })
    }
}

struct Builder<'a> {
    whole: &'a Program,
    funcs: Numbers,
    statics: Numbers,
    externs: Numbers,
}

impl Builder<'_> {
    fn renumber(&mut self, c: &mut Const) {
        // An id the program doesn't have stays one the part doesn't have.
        let known = |id: u32, len: usize| (id as usize) < len;
        match c {
            Const::Func(f) if known(f.0, self.whole.funcs.len()) => *f = FuncId(self.funcs.of(f.0)),
            Const::Static(s) if known(s.0, self.whole.statics.len()) => {
                *s = StaticId(self.statics.of(s.0));
            }
            Const::Extern(e) if known(e.0, self.whole.externs.len()) => {
                *e = ExternId(self.externs.of(e.0));
            }
            Const::Func(f) => f.0 = u32::MAX,
            Const::Static(s) => s.0 = u32::MAX,
            Const::Extern(e) => e.0 = u32::MAX,
            Const::Int(_) | Const::Float(_) | Const::Bool(_) | Const::Unit => {}
        }
    }
}

/// Calls `visit` with every constant of `f`'s code and every function or extern it calls (as the
/// constant naming it).
pub(crate) fn for_each_id(f: &mut Function, visit: &mut impl FnMut(&mut Const)) {
    // Call-site hints, which this backend ignores.
    f.inline_calls.clear();
    for block in &mut f.blocks {
        for stmt in &mut block.stmts {
            let mut operand = |op: &mut Operand| constant(op, visit);
            match stmt {
                Stmt::Assign(_, rv) => match rv {
                    Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => operand(a),
                    Rvalue::Binary(_, a, b) => [a, b].into_iter().for_each(operand),
                    Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                        ops.iter_mut().for_each(operand);
                    }
                    Rvalue::AddrOf(_) => {}
                },
                Stmt::MemCopy { dst, src, .. } => [dst, src].into_iter().for_each(operand),
                Stmt::MemCopyDyn { dst, src, len, .. } => {
                    [dst, src, len].into_iter().for_each(operand);
                }
                Stmt::MemSet { dst, byte, len } => [dst, byte, len].into_iter().for_each(operand),
                Stmt::Nop => {}
            }
        }
        match &mut block.term {
            Terminator::Branch { cond: op, .. }
            | Terminator::Switch { value: op, .. }
            | Terminator::Return(op) => constant(op, visit),
            Terminator::Call { callee, args, .. } => {
                match callee {
                    Callee::Func(f) => {
                        let mut c = Const::Func(*f);
                        visit(&mut c);
                        if let Const::Func(new) = c {
                            *f = new;
                        }
                    }
                    Callee::Extern(e) => {
                        let mut c = Const::Extern(*e);
                        visit(&mut c);
                        if let Const::Extern(new) = c {
                            *e = new;
                        }
                    }
                    Callee::Ptr(through) => constant(&mut through.target, visit),
                }
                args.iter_mut().for_each(|a| constant(a, visit));
            }
            Terminator::Goto(_) | Terminator::Unreachable => {}
        }
    }
}

fn constant(op: &mut Operand, visit: &mut impl FnMut(&mut Const)) {
    if let Operand::Const(c, _) = op {
        visit(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_vir::vir::{BasicBlock, BlockId, ExternFn, Linkage, Place, StaticData, Ty};

    fn function(symbol: &str, stmts: Vec<Const>, term: Terminator) -> Function {
        let mut f = Function::new(symbol.into(), vec![], Ty::Unit, Linkage::Internal);
        let use_of = |c| {
            let op = Operand::Const(c, Ty::Ptr);
            Stmt::Assign(Place::local(velt_vir::vir::Local(0)), Rvalue::Use(op))
        };
        f.blocks.push(BasicBlock {
            stmts: stmts.into_iter().map(use_of).collect(),
            term,
        });
        f
    }

    fn call(callee: Callee) -> Terminator {
        Terminator::Call {
            callee,
            args: vec![],
            dest: None,
            next: BlockId(0),
            unwind: None,
        }
    }

    fn table(byte: u8, relocs: Vec<(u32, Const)>) -> StaticData {
        StaticData {
            bytes: vec![byte; 16],
            align: 8,
            relocs,
            ..Default::default()
        }
    }

    /// `edited` calls `callee` and an extern and names the static `2`, which points at `method`
    /// and at the static `1`, which points back: those are the part, `edited` alone with a body.
    /// `other`, the static `0` and the extern nobody of them names stay out.
    #[test]
    fn a_part_is_what_the_defined_functions_name() {
        let ret = || Terminator::Return(Operand::Const(Const::Unit, Ty::Unit));
        let ext = |symbol: &str| ExternFn {
            symbol: symbol.into(),
            params: vec![],
            ret: Ty::Unit,
            noreturn: false,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        };
        let mut edited = function(
            "edited",
            vec![Const::Static(StaticId(2)), Const::int(5)],
            call(Callee::Func(FuncId(1))),
        );
        edited.blocks.push(BasicBlock {
            stmts: vec![],
            term: call(Callee::Extern(ExternId(1))),
        });
        let program = Program {
            funcs: vec![
                function("other", vec![Const::Static(StaticId(0))], ret()),
                function("callee", vec![Const::Static(StaticId(0))], ret()),
                function("method", vec![], ret()),
                edited,
            ],
            externs: vec![ext("unused"), ext("used")],
            statics: vec![
                table(0, vec![]),
                table(1, vec![(0, Const::Static(StaticId(2)))]),
                table(
                    2,
                    vec![(0, Const::Func(FuncId(2))), (8, Const::Static(StaticId(1)))],
                ),
            ],
            ..Program::default()
        };
        let part = of(&program, &[3]);
        let p = &part.program;
        let names: Vec<(&str, usize)> = (p.funcs.iter())
            .map(|f| (f.symbol.as_str(), f.blocks.len()))
            .collect();
        assert_eq!(names, [("edited", 2), ("callee", 0), ("method", 0)]);
        assert_eq!(p.externs.len(), 1);
        assert_eq!(p.externs[0].symbol, "used");
        let bytes: Vec<u8> = p.statics.iter().map(|s| s.bytes[0]).collect();
        assert_eq!(bytes, [2, 1]);
        assert_eq!(part.statics, FxHashMap::from_iter([(2, 0), (1, 1)]));
        // The code and the tables name them by their new numbers.
        assert!(matches!(
            &p.funcs[0].blocks[0].stmts[0],
            Stmt::Assign(
                _,
                Rvalue::Use(Operand::Const(Const::Static(StaticId(0)), _))
            )
        ));
        assert!(matches!(
            &p.funcs[0].blocks[1].term,
            Terminator::Call {
                callee: Callee::Extern(ExternId(0)),
                ..
            }
        ));
        assert!(matches!(
            p.statics[0].relocs[..],
            [(0, Const::Func(FuncId(2))), (8, Const::Static(StaticId(1)))]
        ));
        assert!(matches!(
            p.statics[1].relocs[..],
            [(0, Const::Static(StaticId(0)))]
        ));
    }
}
