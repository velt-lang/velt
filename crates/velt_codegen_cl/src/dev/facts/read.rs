//! The facts of a whole program, with what else is read of all its functions before their code is made.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_vir::fingerprint::{Canon, Mode};
use velt_vir::vir::{Const, ExternId, Function, Program, StaticId};

use super::super::positions;
use super::{
    function_facts, layouts, main_code, module_state, references, symbol, tables, type_tables,
    unused_by, Facts, PinnedStatics, StateHooks, AT_A_TIME,
};

/// What making the code of a whole program goes by besides its [`Facts`] ([`Facts::read`]).
pub(crate) struct Read {
    /// [`crate::externs::used`].
    pub used: Vec<bool>,
    /// Of each function: [`positions::named`].
    pub positions: Vec<Vec<usize>>,
}

/// What is read of one function while its body is out.
struct Seen<'a> {
    func: std::borrow::Cow<'a, Function>,
    refs: Vec<(u32, bool)>,
    passed: Option<StaticId>,
    externs: Vec<ExternId>,
    positions: Vec<usize>,
}

impl Facts {
    /// The facts of `program`, and what else is read of all its functions before their code is made,
    /// first by `check`: in one go, as a body put away is taken out for each reader anew otherwise.
    pub(crate) fn read(
        program: &Program,
        check: impl Fn(usize, &Function) -> Result<(), Vec<String>> + Sync,
    ) -> Result<(Facts, Read), Vec<String>> {
        let canon = Canon::new(program, Mode::HotReload);
        let (tables, repeated) = tables(program, &canon);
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
        };
        facts.layouts = layouts(program, &canon);
        for data in &program.statics {
            for (_, target) in &data.relocs {
                if let Const::Func(f) = target {
                    facts.address_taken.insert(symbol(program, f.0));
                }
            }
        }
        let pinned = PinnedStatics::of_all(program);
        let hooks = StateHooks::new();
        let (mut refs, mut passed, mut externs) = (vec![], vec![], vec![]);
        let (mut positions, mut errs) = (vec![], vec![]);
        for (at, some) in (0..)
            .step_by(AT_A_TIME)
            .zip(program.funcs.chunks(AT_A_TIME))
        {
            let seen = crate::bodies::each_at(some, |i, f| -> Result<Seen, Vec<String>> {
                let func = f.whole();
                check(at + i, &func)?;
                Ok(Seen {
                    refs: references(&func),
                    passed: hooks.passed(program, &func),
                    externs: crate::externs::used_by(&func),
                    positions: positions::named(program, &func),
                    func,
                })
            });
            for (i, seen) in (at..).zip(seen) {
                let seen = match seen {
                    Ok(seen) if errs.is_empty() => seen,
                    Ok(_) => continue,
                    Err(e) => {
                        errs.extend(e);
                        continue;
                    }
                };
                let (fn_facts, main) = function_facts(program, &canon, &pinned, i, &seen.func);
                facts.main.extend(main);
                facts.funcs.insert(seen.func.symbol.clone(), fn_facts);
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
        facts.main_code = main_code(program, &canon, &facts);
        facts.module_state = module_state(program, &canon, passed);
        let desc = facts.module_state.as_ref().map(|m| m.desc);
        facts.type_tables = type_tables(program, &canon, desc);
        let used = crate::externs::used_of(program, externs);
        Ok((facts, Read { used, positions }))
    }
}
