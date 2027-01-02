//! Facts about parameters from the calls of a function (design #525, step 4's parameter rule,
//! for constant arguments only): an internal function whose address is never taken is called
//! only by the direct calls in the program, so its parameter holds one of the values they pass.
//! When every call passes a constant there (`run(50000000, false)`), the parameter's fact is
//! the join of those constants, and a loop bounded by it (`i < iterations`) narrows.

use rustc_hash::FxHashMap;

use velt_vir::vir::{
    CallNotes, Callee, Const, Function, Linkage, Operand, StaticData, Terminator, Ty,
};

use super::fact::Fact;

/// Per function symbol: the facts of its parameters (`None`: any value).
pub(crate) type ParamFacts = FxHashMap<String, Vec<Option<Fact>>>;

/// The parameter facts of `funcs`' internal functions whose every call passes constants.
pub(crate) fn of(funcs: &[Function], statics: &[StaticData]) -> ParamFacts {
    let parts: Vec<Calls> = funcs.iter().map(calls_of).collect();
    merge(funcs, statics, &parts)
}

/// One function's part of [`of`]: the functions whose address it takes, and per function it
/// calls the join of its calls' argument facts (`None`: a non-constant; the list empty where every
/// one is, as most are), in the order met.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Calls {
    taken: Vec<u32>,
    calls: Vec<(u32, Vec<Option<Fact>>)>,
}

/// The join of two calls' argument facts.
fn join(
    old: &[Option<Fact>],
    new: impl Iterator<Item = Option<Fact>> + Clone,
) -> Vec<Option<Fact>> {
    listed((old.iter().copied().zip(new)).map(|(a, b)| a.zip(b).map(|(a, b)| a.join(b))))
}

/// `facts` as [`Calls`] lists them.
fn listed(facts: impl Iterator<Item = Option<Fact>> + Clone) -> Vec<Option<Fact>> {
    match facts.clone().any(|f| f.is_some()) {
        true => facts.collect(),
        false => vec![],
    }
}

/// What `f` contributes to [`of`].
pub(crate) fn calls_of(f: &Function) -> Calls {
    let mut out = Calls::default();
    let mut visit = |op: &Operand| {
        if let Operand::Const(Const::Func(id), _) = op {
            out.taken.push(id.0);
        }
    };
    for b in &f.blocks {
        b.stmts
            .iter()
            .for_each(|s| crate::visit::stmt_operands(s, &mut visit));
        crate::visit::term_operands(&b.term, &mut visit);
    }
    for b in &f.blocks {
        if let Terminator::Call {
            callee: Callee::Func(id),
            args,
            ..
        } = &b.term
        {
            let facts = args.iter().map(|a| match a {
                Operand::Const(c, ty) => Fact::of_const(c, *ty),
                Operand::Copy(_) => None,
            });
            out.call(id.0, facts);
        }
    }
    out.taken.shrink_to_fit();
    out.calls.shrink_to_fit();
    out
}

impl Calls {
    /// [`calls_of`] the function `notes` are of.
    pub(crate) fn noted(notes: &CallNotes) -> Calls {
        let mut out = Calls {
            taken: notes.taken.iter().map(|f| f.0).collect(),
            calls: vec![],
        };
        for (id, args) in &notes.calls {
            let fact = |(c, ty): &(Const, Ty)| Fact::of_const(c, *ty);
            out.call(id.0, args.iter().map(|a| a.as_ref().and_then(fact)));
        }
        out.calls.shrink_to_fit();
        out
    }

    fn call(&mut self, id: u32, facts: impl Iterator<Item = Option<Fact>> + Clone) {
        match self.calls.iter_mut().find(|(c, _)| *c == id) {
            Some((_, old)) => *old = join(old, facts),
            None => self.calls.push((id, listed(facts))),
        }
    }
}

/// [`of`] from each function's [`calls_of`].
pub(crate) fn merge(funcs: &[Function], statics: &[StaticData], parts: &[Calls]) -> ParamFacts {
    let n = funcs.len();
    let mut taken = vec![false; n];
    let mut take = |id: u32| {
        if let Some(t) = taken.get_mut(id as usize) {
            *t = true;
        }
    };
    for s in statics {
        for (_, c) in &s.relocs {
            if let Const::Func(id) = c {
                take(id.0);
            }
        }
    }
    // Per callee: the join of the argument facts of every call (`None` for a non-constant).
    let mut calls: Vec<Option<Vec<Option<Fact>>>> = vec![None; n];
    for part in parts {
        part.taken.iter().for_each(|&id| take(id));
        for (id, facts) in &part.calls {
            let Some(slot) = calls.get_mut(*id as usize) else {
                continue;
            };
            *slot = Some(match slot.take() {
                None => facts.clone(),
                Some(old) => join(&old, facts.iter().copied()),
            });
        }
    }
    let mut out = ParamFacts::default();
    for (i, f) in funcs.iter().enumerate() {
        let internal = matches!(f.linkage, Linkage::Internal);
        if let (true, false, Some(facts)) = (internal, taken[i], calls[i].take()) {
            if facts.iter().any(Option::is_some) && facts.len() == f.params.len() {
                out.insert(f.symbol.clone(), facts);
            }
        }
    }
    out
}

/// The packages a program uses, std among them: not the one that is built itself, nor files of none.
/// Their functions are told by their symbols.
#[derive(Clone, Debug, Default)]
pub struct Libraries(Vec<String>);

impl Libraries {
    /// `names`: the packages' names, as their modules' paths start.
    pub fn new<'a>(names: impl IntoIterator<Item = &'a str>) -> Libraries {
        Libraries(names.into_iter().map(velt_vir::mangle::mangle).collect())
    }

    /// Is `symbol` a function of one of them? (`P`: in a module of the package, `N`: in its entry.)
    fn have(&self, symbol: &str) -> bool {
        let of = |package: &String| symbol.strip_prefix(package.as_str());
        (self.0.iter().filter_map(of)).any(|rest| rest.starts_with(['P', 'N']))
    }
}

/// [`merge`] for `velt dev`, whose facts stay the same over most edits: a call that passes another
/// number (a text's length, a size) would have the callee optimized again, whose code as lowered
/// is gone. A whole number is known by its sign and whether it fits 32 bits or a double, which is
/// what loops and indexes narrow by; a flag by its value; any other number not at all.
///
/// Nothing is said of the functions of `libraries`: most of what a program passes one it passes in a line or
/// two (the start of a `reduce`), so an everyday edit passes something else, while the code that narrower
/// parameters give there is hardly any faster.
pub(crate) fn merge_rounded(
    funcs: &[Function],
    statics: &[StaticData],
    parts: &[Calls],
    libraries: &Libraries,
) -> ParamFacts {
    let mut out = merge(funcs, statics, parts);
    out.retain(|symbol, _| !libraries.have(symbol));
    for f in funcs {
        if let Some(facts) = out.get_mut(&f.symbol) {
            for (fact, ty) in facts.iter_mut().zip(&f.params) {
                *fact = fact.and_then(|fact| rounded(fact, *ty));
            }
            if facts.iter().all(Option::is_none) {
                out.remove(&f.symbol);
            }
        }
    }
    out
}

/// Do the facts `params` hold for these calls of functions of `funcs` too? `Err`: a function of which
/// one doesn't. Where they do, no other caller has to be asked: the facts held for all of them, and
/// one that holds for every call may be used, also where an edit left calls that would give a
/// narrower one.
pub(crate) fn hold(params: &ParamFacts, funcs: &[Function], new: &Calls) -> Result<(), u32> {
    let known = |id: u32| {
        let f = funcs.get(id as usize)?;
        Some((f, params.get(&f.symbol)?))
    };
    if let Some(&id) = new.taken.iter().find(|&&id| known(id).is_some()) {
        return Err(id);
    }
    for (id, args) in &new.calls {
        let Some((f, facts)) = known(*id) else {
            continue;
        };
        let holds = |(k, fact): (usize, &Option<Fact>)| {
            fact.is_none_or(|fact| {
                (args.get(k).copied().flatten()).is_some_and(|new| fact.join(new) == fact)
            })
        };
        if facts.len() != f.params.len() || !facts.iter().enumerate().all(holds) {
            return Err(*id);
        }
    }
    Ok(())
}

/// The fact of [`merge_rounded`] for `fact` of a parameter of type `ty`.
fn rounded(fact: Fact, ty: Ty) -> Option<Fact> {
    if ty == Ty::Bool {
        return Some(fact);
    }
    if !fact.exact_int() {
        return None;
    }
    let small = f64::from(i32::MAX);
    let bound = match fact.magnitude() <= small {
        true => small,
        false => super::fact::TWO_53 - 1.0,
    };
    let all = Fact::top(ty);
    Some(Fact {
        lo: if fact.lo < 0.0 { -bound } else { 0.0 }.max(all.lo),
        hi: if fact.hi > 0.0 { bound } else { 0.0 }.min(all.hi),
        ..fact
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// New calls may use what a function was found to take where each passes it such a value: not
    /// another number, not one that isn't known, and not its address.
    #[test]
    fn facts_hold_for_calls_that_pass_what_they_say() {
        use velt_vir::vir::Linkage;
        let f = |name: &str| {
            Function::new(
                name.into(),
                vec![Ty::I64, Ty::Bool],
                Ty::Unit,
                Linkage::Internal,
            )
        };
        let funcs = [f("known"), f("other")];
        let small = rounded(Fact::int(3, 3), Ty::I64);
        let params = ParamFacts::from_iter([("known".to_string(), vec![small, None])]);
        let call = |id: u32, args: Vec<Option<Fact>>| Calls {
            taken: vec![],
            calls: vec![(id, args)],
        };
        let int = |v: i128| Some(Fact::int(v, v));
        let ok = |c: &Calls| hold(&params, &funcs, c);
        assert_eq!(ok(&call(0, vec![int(8), None])), Ok(()));
        assert_eq!(ok(&call(0, vec![int(-8), None])), Err(0));
        assert_eq!(ok(&call(0, vec![int(5_000_000_000), None])), Err(0));
        assert_eq!(ok(&call(0, vec![None, int(1)])), Err(0));
        assert_eq!(
            ok(&call(0, vec![])),
            Err(0),
            "none of its arguments is known"
        );
        assert_eq!(ok(&call(1, vec![])), Ok(()), "nothing is said of it");
        let taken = |id: u32| Calls {
            taken: vec![id],
            calls: vec![],
        };
        assert_eq!((ok(&taken(0)), ok(&taken(1))), (Err(0), Ok(())));
    }

    /// `velt dev` says of the program's own functions what every call passes, and nothing of a library's.
    #[test]
    fn a_library_s_functions_take_anything_under_velt_dev() {
        let of =
            |symbol: &str| Function::new(symbol.into(), vec![Ty::I64], Ty::Unit, Linkage::Internal);
        // (A folder of the program's own may start as a package is called.)
        let names = [
            "std/prelude::pad",
            "ui-kit::entry",
            "ui-kit/grid::fr",
            "@a/b/c::d",
            "main::own",
            "ui-kits/grid::own",
            "@a::own",
        ];
        let funcs = names.map(|name| of(&velt_vir::mangle::mangle(name)));
        let one = Some(Fact::int(1, 1));
        let calls = Calls {
            taken: vec![],
            calls: (0..names.len() as u32).map(|f| (f, vec![one])).collect(),
        };
        let known = |facts: ParamFacts| {
            let mut names: Vec<_> = facts.into_keys().collect();
            names.sort();
            names
        };
        let parts = [calls];
        assert_eq!(known(merge(&funcs, &[], &parts)).len(), names.len());
        let libraries = Libraries::new(["std", "ui-kit", "@a/b"]);
        let own = known(merge_rounded(&funcs, &[], &parts, &libraries));
        assert!(
            own.len() == 3 && own.iter().all(|f| f.ends_with("N3own")),
            "{own:?}"
        );
    }

    /// Another number of the same sign and size gives the same fact, which holds both.
    #[test]
    fn a_rounded_fact_holds_the_numbers_near_it() {
        let of = |x: f64| rounded(Fact::float(x), Ty::F64);
        let int = |v: i128| rounded(Fact::int(v, v), Ty::I64);
        assert_eq!(of(3.0), of(8.0));
        assert_eq!(int(3), int(8));
        assert_eq!(int(5_000_000_000), int(6_000_000_000));
        assert_ne!(int(3), int(-3));
        assert_ne!(int(3), int(5_000_000_000));
        for v in [
            0i128,
            1,
            -1,
            2_147_483_647,
            -2_147_483_648,
            9_007_199_254_740_991,
        ] {
            let r = int(v).expect("a whole number");
            assert!(
                r.lo <= v as f64 && v as f64 <= r.hi && r.exact_int(),
                "{v}: {r:?}"
            );
        }
        let byte = rounded(Fact::int(200, 200), Ty::U8).expect("a whole number");
        assert!(byte.fits(Ty::U8), "{byte:?}");
        assert_eq!(of(0.5), None);
        assert_eq!(of(f64::NAN), None);
        assert!(of(-0.0).is_some_and(|r| r.neg_zero));
        // A flag stays what it is.
        let no = Fact::int(0, 0);
        assert_eq!(rounded(no, Ty::Bool), Some(no));
    }
}
