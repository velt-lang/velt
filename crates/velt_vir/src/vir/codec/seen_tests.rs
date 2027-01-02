use std::collections::BTreeMap;

use super::tests::{functions, statements, terminators, types};
use super::*;

fn agg(id: AggId) -> u128 {
    u128::from(id.0) << 64
}

/// What is seen of the code and what it names.
fn code(f: &Function) -> (Vec<u8>, String) {
    let mut own = vec![];
    let seen = f.see(&mut own, &agg);
    (seen.code, format!("{:?}", seen.named))
}

fn of(stmts: Vec<Stmt>, term: Terminator) -> Function {
    let mut f = functions().remove(0);
    f.blocks = vec![BasicBlock { stmts, term }];
    f
}

#[test]
fn a_body_is_seen_as_it_is() {
    for f in functions() {
        let mut own = vec![];
        let seen = f.see(&mut own, &agg);
        let mut consts = vec![];
        crate::notes::each_const(&f, &mut |c| match c {
            Const::Func(_) | Const::Extern(_) | Const::Static(_) => consts.push(format!("{c:?}")),
            _ => {}
        });
        consts.extend(f.blocks.iter().filter_map(|b| match &b.term {
            Terminator::Call { callee, .. } => match callee {
                Callee::Func(f) => Some(format!("{:?}", Const::Func(*f))),
                Callee::Extern(e) => Some(format!("{:?}", Const::Extern(*e))),
                Callee::Ptr(_) => None,
            },
            _ => None,
        }));
        let mut named: Vec<String> = seen.named.iter().map(|c| format!("{c:?}")).collect();
        consts.sort();
        named.sort();
        assert_eq!(named, consts);

        assert_eq!(seen.locals.len(), f.locals.len());
        for (seen, l) in seen.locals.iter().zip(&f.locals) {
            assert_eq!(seen.name, l.name());
            let debug = l.debug();
            assert_eq!(format!("{:?}", seen.debug.as_ref()), format!("{debug:?}"));
            assert_eq!((seen.lent, seen.counts_live), (l.lent, l.counts_live));
        }

        let counts: Vec<usize> = seen.counts.iter().map(|&n| n as usize).collect();
        let blocks: Vec<usize> = f.locs.iter().map(Vec::len).collect();
        assert_eq!(counts, blocks);
        let runs = (seen.runs.iter()).flat_map(|&(n, at)| std::iter::repeat_n(at, n as usize));
        let locs: Vec<Option<SrcLoc>> = f.locs.iter().flatten().copied().collect();
        assert_eq!(runs.collect::<Vec<_>>(), locs);
    }
}

#[test]
fn a_body_put_away_is_seen_alike() {
    let said = |f: &Function| {
        let mut own = vec![];
        let seen = f.see(&mut own, &agg);
        let locals = (seen.locals.iter())
            .map(|l| format!("{:?}{:?}{}{}", l.name, l.debug, l.lent, l.counts_live));
        let locals: Vec<String> = locals.collect();
        let rest = format!("{:?}{:?}{:?}", seen.named, seen.counts, seen.runs);
        (seen.code, locals, rest)
    };
    for f in functions() {
        let mut away = f.clone();
        away.pack();
        assert_eq!(away.is_packed(), !f.blocks.is_empty());
        assert_eq!(said(&away), said(&f));
    }
}

/// Everything that tells two bodies apart is in what is seen of them.
#[test]
fn no_two_statements_are_seen_alike() {
    let end = || Terminator::Unreachable;
    let mut all: Vec<Function> = (statements().into_iter())
        .map(|s| of(vec![s], end()))
        .collect();
    all.extend(
        terminators()
            .into_iter()
            .skip_while(|t| *t == end())
            .map(|t| of(vec![], t)),
    );
    all.extend(types().into_iter().map(|ty| {
        let mut f = of(vec![], end());
        f.locals.push(LocalDecl::new(ty, None));
        f
    }));
    all.push(of(vec![Stmt::Nop, Stmt::Nop], end()));
    let mut seen = BTreeMap::new();
    for f in &all {
        let types: Vec<Ty> = f.locals.iter().map(|l| l.ty).collect();
        let body = format!("{:?} {types:?}", f.blocks);
        let same = seen.entry(code(f)).or_insert_with(|| body.clone());
        assert_eq!(*same, body);
    }
}

/// A number of the program is no part of the code: an aggregate is there by what it is.
#[test]
fn numbers_of_the_program_are_told_apart() {
    let end = || Terminator::Unreachable;
    let name = |id: u32| {
        let named = Operand::Const(Const::Func(FuncId(id)), Ty::Ptr);
        let made = Rvalue::Aggregate(AggId(id), vec![named]);
        of(vec![Stmt::Assign(Place::local(Local(0)), made)], end())
    };
    let (one, other) = (name(3), name(70_000));
    let mut own = vec![];
    let same = one.see(&mut own, &|_| 7).code;
    let mut own = vec![];
    let seen = other.see(&mut own, &|_| 7);
    assert_eq!(seen.code, same);
    assert_eq!(seen.named, [Const::Func(FuncId(70_000))]);
    assert_ne!(code(&one).0, code(&other).0);
}
