//! The facts of a whole program, with what else is read of all its functions before their code is made.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_vir::fingerprint::{Canon, Mode};
use velt_vir::vir::{Const, ExternId, Function, Program, StaticId};

use super::super::positions;
use super::{
    asked, function_facts, layouts, main_code, module_state, references, symbol, tables,
    type_tables, unused_by, Facts, FunctionFacts, PinnedStatics, StateHooks, AT_A_TIME,
};

/// What making the code of a whole program goes by besides its [`Facts`] ([`Facts::read`]).
pub(crate) struct Read {
    /// [`crate::externs::used`].
    pub used: Vec<bool>,
    /// Of each function: [`positions::named`].
    pub positions: Vec<Vec<usize>>,
    /// The same: what it refers to ([`super::super::kept::refs_of`]), kept for the first save.
    pub refs: Vec<Box<[u32]>>,
}

/// What is read of one function while its body is out.
#[derive(PartialEq)]
struct Seen {
    facts: FunctionFacts,
    main: FxHashSet<String>,
    refs: Vec<(u32, bool)>,
    passed: Option<StaticId>,
    externs: Vec<ExternId>,
    positions: Vec<usize>,
}

/// What a session reads of one function, read before it gets the program ([`reader`]): the function
/// verified, and its facts. Or what is wrong with it.
pub struct FunctionRead(Result<Seen, Vec<String>>);

/// Reads a function of a program, by index.
pub type Reader<'p> = Box<dyn Fn(usize, &Function) -> FunctionRead + Sync + 'p>;

/// Reads the functions of `program` for the session that is to run it ([`super::super::DevSession::knows`]).
/// Of the functions besides the one it is given it reads the declarations alone.
pub fn reader(program: &Program) -> Reader<'_> {
    let reading = Reading::of(program);
    Box::new(move |i, f| {
        let checked = velt_vir::verify_function(program, velt_vir::vir::FuncId(i as u32), f);
        FunctionRead(checked.map(|()| reading.read(i, f)))
    })
}

/// What reading the functions of a program goes by.
struct Reading<'p> {
    program: &'p Program,
    canon: Canon<'p>,
    pinned: PinnedStatics,
    hooks: StateHooks,
}

impl<'p> Reading<'p> {
    fn of(program: &'p Program) -> Reading<'p> {
        Reading {
            program,
            canon: Canon::new(program, Mode::HotReload),
            pinned: PinnedStatics::of_all(program),
            hooks: StateHooks::new(),
        }
    }

    fn read(&self, i: usize, func: &Function) -> Seen {
        let program = self.program;
        let (facts, main) = function_facts(program, &self.canon, &self.pinned, i, func);
        Seen {
            facts,
            main,
            refs: references(func),
            passed: self.hooks.passed(program, func),
            externs: crate::externs::used_by(func),
            positions: positions::named(program, func),
        }
    }
}

impl Facts {
    /// The facts of `program`, and what else is read of all its functions before their code is made,
    /// first by `check`: in one go, as a body put away is taken out for each reader anew otherwise.
    /// `known`: what was read of some already, by index.
    pub(crate) fn read(
        program: &Program,
        known: Vec<Option<FunctionRead>>,
        check: impl Fn(usize, &Function) -> Result<(), Vec<String>> + Sync,
    ) -> Result<(Facts, Read), Vec<String>> {
        let reading = Reading::of(program);
        let canon = &reading.canon;
        let (tables, repeated) = tables(program, canon);
        let mut facts = Facts {
            funcs: FxHashMap::default(),
            layouts: FxHashMap::default(),
            address_taken: FxHashSet::default(),
            unused: FxHashSet::default(),
            main: FxHashSet::default(),
            main_code: FxHashMap::default(),
            module_state: None,
            tables,
            repeated,
            type_tables: FxHashMap::default(),
            leaving: vec![],
            asked: asked(program, canon),
        };
        facts.layouts = layouts(program, canon);
        for data in &program.statics {
            for (_, target) in &data.relocs {
                if let Const::Func(f) = target {
                    facts.address_taken.insert(symbol(program, f.0));
                }
            }
        }
        let mut known = known;
        known.resize_with(program.funcs.len(), || None);
        let mut known = known.into_iter();
        let (mut refs, mut passed, mut externs) = (vec![], vec![], vec![]);
        let (mut positions, mut errs) = (vec![], vec![]);
        for (at, some) in (0..)
            .step_by(AT_A_TIME)
            .zip(program.funcs.chunks(AT_A_TIME))
        {
            let known: Vec<_> = known.by_ref().take(some.len()).collect();
            let seen = crate::bodies::each_at(some, |i, f| {
                if known[i].is_some() && cfg!(not(debug_assertions)) {
                    return None;
                }
                let func = f.whole();
                Some(check(at + i, &func).map(|()| reading.read(at + i, &func)))
            });
            for (f, (known, seen)) in some.iter().zip(known.into_iter().zip(seen)) {
                let known = known.map(|k| k.0);
                debug_assert!(
                    match (&known, &seen) {
                        (Some(Ok(known)), Some(Ok(seen))) => known == seen,
                        (Some(known), Some(seen)) => known.is_err() == seen.is_err(),
                        _ => true,
                    },
                    "ICE: `{}` was changed after it was read",
                    f.symbol
                );
                let seen = known.or(seen).expect("ICE: a function nobody read");
                let seen = match seen {
                    Ok(seen) if errs.is_empty() => seen,
                    Ok(_) => continue,
                    Err(e) => {
                        errs.extend(e);
                        continue;
                    }
                };
                facts.main.extend(seen.main);
                facts.funcs.insert(f.symbol.clone(), seen.facts);
                refs.push(seen.refs);
                passed.push(seen.passed);
                externs.extend(seen.externs);
                positions.push(seen.positions);
            }
        }
        if !errs.is_empty() {
            return Err(errs);
        }
        facts.unused = unused_by(program, |i| refs[i].iter().map(|&(to, _)| to));
        facts
            .address_taken
            .extend(facts.funcs.values().flat_map(|f| f.address_refs.clone()));
        facts.main_code = main_code(program, canon, &facts);
        facts.module_state = module_state(program, canon, passed);
        let desc = facts.module_state.as_ref().map(|m| m.desc);
        facts.type_tables = type_tables(program, canon, desc);
        let used = crate::externs::used_of(program, externs);
        let refs = refs.into_iter().map(super::super::kept::refs_of).collect();
        let read = Read {
            used,
            positions,
            refs,
        };
        Ok((facts, read))
    }
}
