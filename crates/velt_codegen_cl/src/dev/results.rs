//! The size of a result that is written through a pointer: what tells apart two functions whose
//! code takes and gives the same machine values (`() => string` and one that gives a function both
//! take their environment and where to write). A call and the function it reaches agree on it.

use rustc_hash::FxHashMap;
use velt_vir::vir::{Callee, Function, Operand, Place, Program, Rvalue, Stmt, Terminator, Ty};

/// How many thunks that only hand their result's place on are looked through.
const THUNKS: u32 = 4;

/// Which parameter of function `f` points at where it writes its result, and the result's size;
/// `None` where it has none or the size isn't known.
pub(super) fn written(program: &Program, f: usize) -> Option<(usize, u64)> {
    let mut f = f;
    let first = own(program.funcs.get(f)?)?.0;
    for _ in 0..THUNKS {
        let func = program.funcs.get(f)?;
        match own(func)? {
            (_, Some(size)) => return Some((first, size)),
            (at, None) => f = handed_on(func, at)?,
        }
    }
    None
}

/// The parameter for the result (`ret.out`, velt_vir lower/abi.rs), and its size where the
/// function says it.
fn own(func: &Function) -> Option<(usize, Option<u64>)> {
    let named =
        |i: &usize| (func.locals.get(*i)).is_some_and(|l| l.name.as_deref() == Some("ret.out"));
    let at = (0..func.params.len()).find(named)?;
    let size = func.param_attr(at).dereferenceable;
    Some((at, (size > 0).then_some(size)))
}

/// The one function `func` calls with its parameter `at` as the place of the result.
fn handed_on(func: &Function, at: usize) -> Option<usize> {
    let mut to = func.blocks.iter().filter_map(|b| match &b.term {
        Terminator::Call {
            callee: Callee::Func(f),
            args,
            ..
        } if args.iter().any(|a| local(a) == Some(at)) => Some(f.0 as usize),
        _ => None,
    });
    let first = to.next()?;
    to.next().is_none().then_some(first)
}

fn local(op: &Operand) -> Option<usize> {
    match op {
        Operand::Copy(Place { local, proj }) if proj.is_empty() => Some(local.0 as usize),
        _ => None,
    }
}

/// The size of what each argument of `func`'s calls points at, where that is a variable of
/// `func`'s, or the place of its own result.
pub(super) struct Pointed<'f> {
    program: &'f Program,
    func: &'f Function,
    /// The temporaries set once, to a whole variable's address: the variable.
    variables: FxHashMap<usize, Option<usize>>,
}

impl<'f> Pointed<'f> {
    pub fn of(program: &'f Program, func: &'f Function) -> Pointed<'f> {
        let mut variables: FxHashMap<usize, Option<usize>> = FxHashMap::default();
        let mut set = |to: &Place, variable: Option<usize>| {
            if to.proj.is_empty() {
                (variables.entry(to.local.0 as usize))
                    .and_modify(|v| *v = None)
                    .or_insert(variable);
            }
        };
        for block in &func.blocks {
            for stmt in &block.stmts {
                match stmt {
                    Stmt::Assign(to, Rvalue::AddrOf(p)) if p.proj.is_empty() => {
                        set(to, Some(p.local.0 as usize));
                    }
                    Stmt::Assign(to, _) => set(to, None),
                    _ => {}
                }
            }
            if let Terminator::Call { dest: Some(to), .. } = &block.term {
                set(to, None);
            }
        }
        Pointed {
            program,
            func,
            variables,
        }
    }

    pub fn sizes(&self, args: &[Operand]) -> Vec<Option<u64>> {
        args.iter().map(|a| self.size(local(a)?)).collect()
    }

    fn size(&self, l: usize) -> Option<u64> {
        if let Some(variable) = self.variables.get(&l) {
            let ty = self.func.locals.get((*variable)?)?.ty;
            return (ty != Ty::Unit).then(|| u64::from(self.program.size_align(ty).0));
        }
        let (at, size) = own(self.func)?;
        size.filter(|_| at == l)
    }
}
