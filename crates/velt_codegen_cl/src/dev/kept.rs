//! What a session keeps of the running version between saves, so that a version of which only some
//! functions changed is compared by those alone: the spellings of its types and statics, and
//! indexes over its [`Facts`]. [`Kept::change`] decides what [`classify`] of the whole facts would,
//! or gives up (`None`) where more than functions and new entries at the end of the program's
//! tables changed.
//!
//! [`classify`]: super::classify::classify

use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::fingerprint::{Canon, Fingerprint, Mode, Names};
use velt_vir::vir::{AggId, Changes, Const, Program, StaticData, StaticId};

use super::classify::{self, Decision};
use super::facts::{self, Facts, FunctionFacts};
use super::roles;

/// See the module docs.
pub(crate) struct Kept {
    names: Names,
    /// The key of each function, by index.
    keys: Vec<String>,
    /// How many aggregates and statics there are.
    aggs: usize,
    statics: usize,
    /// How many functions and statics take each key's address ([`Facts::address_taken`]).
    addresses: FxHashMap<String, u32>,
    /// The functions each function refers to, by index ([`refs`]).
    refs: Vec<Box<[u32]>>,
    /// The exported functions, by index.
    exported: FxHashSet<usize>,
    /// The functions that refer to each pinned one ([`FunctionFacts::pinned_refs`]).
    pinned_users: FxHashMap<String, FxHashSet<String>>,
    hooks: facts::StateHooks,
}

/// A version of which functions changed, compared with the running one.
pub(crate) struct Change {
    pub decision: Decision,
    names: Names,
    /// The functions changed and new: index, key, facts, and whether it reaches module state.
    funcs: Vec<(usize, String, FunctionFacts, bool)>,
    /// What those refer to ([`Kept::refs`]).
    refs: Vec<Box<[u32]>>,
    /// The functions nothing reaches now, where that may be others than before.
    unused: Option<FxHashSet<String>>,
}

impl Change {
    /// The functions the running version, whose facts are `facts`, has with code that may make
    /// other values ([`super::classify::changed_functions`]).
    pub fn functions(&self, facts: &Facts) -> Vec<String> {
        (self.funcs.iter())
            .filter(|(_, k, f, _)| (facts.funcs.get(k)).is_some_and(|o| o.makes != f.makes))
            .map(|(_, k, ..)| k.clone())
            .collect()
    }

    /// The functions changed and new, by index.
    pub fn at(&self) -> Vec<usize> {
        self.funcs.iter().map(|(i, ..)| *i).collect()
    }

    /// The indices of the functions to compile, for `keys`, those the decision names.
    pub fn indices(&self, facts: &Facts, keys: &[String]) -> Vec<usize> {
        let own: FxHashMap<&str, usize> = (self.funcs.iter())
            .map(|(i, k, ..)| (k.as_str(), *i))
            .collect();
        let index = |k: &String| {
            let own = own.get(k.as_str()).copied();
            own.or_else(|| facts.funcs.get(k).map(|f| f.index))
        };
        let mut at: Vec<usize> = keys.iter().filter_map(index).collect();
        at.sort_unstable();
        at
    }
}

impl Kept {
    /// What to keep of `program`, the running version, whose facts are `facts`.
    pub fn of(program: &Program, facts: &Facts) -> Kept {
        let mut kept = Kept {
            names: Canon::new(program, Mode::HotReload).into_names(),
            keys: program.funcs.iter().map(|f| f.symbol.clone()).collect(),
            aggs: program.aggs.len(),
            statics: program.statics.len(),
            addresses: FxHashMap::default(),
            refs: crate::bodies::each(&program.funcs, |f| refs(&f.whole())),
            exported: (program.funcs.iter().enumerate())
                .filter(|(_, f)| is_exported(f))
                .map(|(i, _)| i)
                .collect(),
            pinned_users: FxHashMap::default(),
            hooks: facts::StateHooks::new(),
        };
        for data in &program.statics {
            kept.count_static(program, data);
        }
        for (key, f) in &facts.funcs {
            kept.add(key, f);
        }
        kept
    }

    /// The contents of static `i` of the running version, as `Facts::tables` has them.
    pub fn static_print(&self, i: usize) -> Fingerprint {
        self.names.static_fingerprint(StaticId(i as u32))
    }

    /// Compare `program`, which is the running version but for `changed`, with that version, whose facts are `facts`. `None`: something this doesn't follow changed, and
    /// this is of no more use.
    pub fn change(
        &mut self,
        facts: &Facts,
        program: &Program,
        changed: &Changes,
    ) -> Option<Change> {
        let known = self.keys.len();
        if program.funcs.len() < known || changed.renamed || !self.same_tables(program, changed) {
            return None;
        }
        let mut at = changed.funcs.clone();
        at.extend(known..program.funcs.len());
        at.sort_unstable();
        at.dedup();
        // An index is one function's for good; its key could still get a repeated symbol's suffix.
        let other = |i: &usize| {
            let key = self.keys.get(*i);
            key.is_some_and(|key| program.funcs[*i].symbol != *key)
        };
        if at.iter().any(other) {
            return None;
        }
        let desc = facts.module_state.as_ref().map(|m| m.desc);
        // The block's initializers are part of what tells whether it is kept: they are lowered again
        // with any file they initialize something of, mostly to what they were.
        let makes_state = |i: usize| {
            desc.is_some_and(|d| {
                let relocs = &program.statics[d.0 as usize].relocs;
                (relocs.iter()).any(|(_, t)| matches!(t, Const::Func(f) if f.0 as usize == i))
            })
        };
        velt_common::mark("  change: tables");
        let canon = Canon::resume(program, Mode::HotReload, std::mem::take(&mut self.names));
        velt_common::mark("  change: canon");
        let mut funcs = vec![];
        for &i in &at {
            let func = &program.funcs[i];
            let (f, _) =
                facts::function_facts(program, &canon, &facts::PinnedStatics::of_some(), i, func);
            let kept =
                (facts.funcs.get(&func.symbol)).is_some_and(|o| o.fingerprint == f.fingerprint);
            if makes_state(i) && !kept {
                return None;
            }
            let state = self.hooks.passed(program, func);
            // The first function that reaches module state, or another descriptor.
            if state.is_some() && state != desc {
                return None;
            }
            funcs.push((i, func.symbol.clone(), f, state.is_some()));
        }
        velt_common::mark("  change: facts of each");
        // Another reference, a new function or a new table: what is reached may be another.
        let now: Vec<_> = at.iter().map(|&i| refs(&program.funcs[i])).collect();
        let others = program.funcs.len() > known
            || (at.iter()).any(|&i| is_exported(&program.funcs[i]) && !self.exported.contains(&i))
            || program.statics.len() > self.statics
            || at.iter().zip(&now).any(|(&i, now)| self.refs[i] != *now);
        let refs_now = |i: usize| {
            let refs = match at.binary_search(&i) {
                Ok(n) => &now[n],
                Err(_) => &self.refs[i],
            };
            refs.iter().copied()
        };
        let lost = (at.iter().zip(&now)).any(|(&i, now)| {
            let was = self.refs.get(i).map_or(&[][..], |r| &**r);
            was.iter().any(|to| now.binary_search(to).is_err())
                || self.exported.contains(&i) && !is_exported(&program.funcs[i])
        });
        let unused = match (others, lost) {
            (false, false) => None,
            (_, false) => Some(self.reached_too(facts, program, &at, refs_now)),
            (_, true) => Some(facts::unused_by(program, refs_now)),
        };
        velt_common::mark("  change: unused");
        let mut change = Change {
            refs: now,
            unused,
            decision: Decision::Swap(vec![]),
            names: canon.into_names(),
            funcs,
        };
        change.decision = self.decide(facts, &change);
        velt_common::mark("  change: decided");
        Some(change)
    }

    /// [`Facts::unused`] of `program`, where the functions `at`, changed and new, refer to all they
    /// referred to before, and perhaps to more: what is reached now besides is all that is looked at.
    fn reached_too<R: IntoIterator<Item = u32>>(
        &self,
        facts: &Facts,
        program: &Program,
        at: &[usize],
        refs: impl Fn(usize) -> R,
    ) -> FxHashSet<String> {
        let mut unused = facts.unused.clone();
        let new = at.iter().filter(|&&i| i >= self.keys.len());
        unused.extend(new.map(|&i| program.funcs[i].symbol.clone()));
        let mut work: Vec<usize> = vec![];
        for &i in at {
            let f = &program.funcs[i];
            if is_exported(f) {
                unused.remove(&f.symbol);
            }
            if !unused.contains(&f.symbol) {
                work.push(i);
            }
        }
        let tables = program.statics[self.statics..].iter();
        let mut named: Vec<u32> = (tables.flat_map(|s| &s.relocs))
            .filter_map(|(_, target)| match target {
                Const::Func(f) => Some(f.0),
                _ => None,
            })
            .collect();
        loop {
            for to in named {
                if unused.remove(&program.funcs[to as usize].symbol) {
                    work.push(to as usize);
                }
            }
            let Some(i) = work.pop() else { break };
            named = refs(i).into_iter().collect();
        }
        unused
    }

    /// Are the running version's aggregates and statics the first ones of `program`?
    fn same_tables(&self, program: &Program, changed: &Changes) -> bool {
        changed.aggs.is_empty()
            && changed.statics.is_empty()
            && (changed.aggs_from, changed.statics_from) == (self.aggs, self.statics)
            && program.aggs.len() >= self.aggs
            && program.statics.len() >= self.statics
    }

    /// `classify` of the running version and `change`, in its order. Functions, types and statics
    /// were only added, and the module state is the same, so no layout, table or state was lost. A
    /// function no longer used is still in the program (`Facts::unused`).
    fn decide(&self, facts: &Facts, change: &Change) -> Decision {
        let old = |k: &String| facts.funcs.get(k);
        let keys = |of: &dyn Fn(&String, &FunctionFacts) -> bool| {
            let funcs = change.funcs.iter().filter(|(_, k, f, _)| of(k, f));
            let mut keys: Vec<&str> = funcs.map(|(_, k, ..)| k.as_str()).collect();
            keys.sort_unstable();
            keys
        };
        let edited = keys(&|k, f| old(k).is_none_or(|o| o.fingerprint != f.fingerprint));
        if let Some(k) = edited.iter().find(|k| roles::is_ambiguous(k)) {
            return Decision::Restart(classify::ambiguous(k));
        }
        let signatures = keys(&|k, f| old(k).is_some_and(|o| o.signature != f.signature));
        if let Some(k) = signatures.first() {
            return Decision::Restart(classify::other_signature(k));
        }
        if edited.iter().any(|k| facts.main.contains(*k)) {
            return Decision::Restart(classify::MAIN_CHANGED.into());
        }
        let gone = change.unused.iter().flatten().map(String::as_str);
        if let Some(why) = classify::removed(facts, gone) {
            return Decision::Restart(why);
        }
        let both = (change.funcs.iter()).filter_map(|(_, k, now, _)| {
            let was = old(k)?;
            (was.fingerprint != now.fingerprint).then_some((k.as_str(), was, now))
        });
        let shifted = classify::moved_closures(both);
        if let Some(parent) = shifted {
            return Decision::Restart(classify::closures_shifted(&parent));
        }
        Decision::Swap(self.to_compile(change, &edited))
    }

    /// `classify::to_compile`.
    fn to_compile(&self, change: &Change, edited: &[&str]) -> Vec<String> {
        let mut dirty: FxHashSet<&str> = edited.iter().copied().collect();
        let own: FxHashMap<&str, &FunctionFacts> = (change.funcs.iter())
            .map(|(_, k, f, _)| (k.as_str(), f))
            .collect();
        let mut work: Vec<&str> = edited.to_vec();
        while let Some(k) = work.pop() {
            if !roles::is_pinned(k) {
                continue;
            }
            let users = (self.pinned_users.get(k).into_iter().flatten())
                .map(String::as_str)
                .filter(|u| !own.contains_key(u));
            let own_users = (own.iter())
                .filter(|(_, f)| f.pinned_refs.iter().any(|r| r == k))
                .map(|(u, _)| *u);
            for user in users.chain(own_users) {
                if dirty.insert(user) {
                    work.push(user);
                }
            }
        }
        let mut keys: Vec<String> = dirty.into_iter().map(String::from).collect();
        keys.sort();
        keys
    }

    /// Take `change` in: `program` is the running version now, and `facts` its facts.
    pub fn apply(&mut self, facts: &mut Facts, program: &Program, change: Change) {
        for (_, key, ..) in &change.funcs {
            if let Some(old) = facts.funcs.remove(key) {
                self.remove(facts, key, &old);
            }
        }
        self.names = change.names;
        let canon = Canon::resume(program, Mode::HotReload, std::mem::take(&mut self.names));
        for (i, layout) in program.aggs.iter().enumerate().skip(self.aggs) {
            facts.add_layout(&canon, AggId(i as u32), layout);
        }
        for (i, data) in program.statics.iter().enumerate().skip(self.statics) {
            facts.add_static(program, &canon, StaticId(i as u32));
            self.count_static(program, data);
            for (_, target) in &data.relocs {
                if let Const::Func(f) = target {
                    facts
                        .address_taken
                        .insert(program.funcs[f.0 as usize].symbol.clone());
                }
            }
        }
        self.names = canon.into_names();
        (self.aggs, self.statics) = (program.aggs.len(), program.statics.len());
        self.keys.resize(program.funcs.len(), String::new());
        self.refs.resize(program.funcs.len(), Box::default());
        if let Some(unused) = change.unused {
            facts.unused = unused;
        }
        for ((i, key, f, state), refs) in change.funcs.into_iter().zip(change.refs) {
            self.refs[i] = refs;
            match is_exported(&program.funcs[i]) {
                true => self.exported.insert(i),
                false => self.exported.remove(&i),
            };
            self.add(&key, &f);
            facts.address_taken.extend(f.address_refs.iter().cloned());
            if let Some(m) = &mut facts.module_state {
                m.users.retain(|u| *u != key);
                if state {
                    m.users.push(key.clone());
                }
            }
            self.keys[i] = key.clone();
            facts.funcs.insert(key, f);
        }
        if let Some(m) = &mut facts.module_state {
            m.users.sort();
        }
    }

    fn add(&mut self, key: &str, f: &FunctionFacts) {
        for k in &f.address_refs {
            *self.addresses.entry(k.clone()).or_default() += 1;
        }
        for k in &f.pinned_refs {
            let users = self.pinned_users.entry(k.clone()).or_default();
            users.insert(key.to_string());
        }
    }

    /// Takes `f` out of the indexes, and what only it took the address of out of `facts`.
    fn remove(&mut self, facts: &mut Facts, key: &str, f: &FunctionFacts) {
        for k in &f.address_refs {
            if let Some(n) = self.addresses.get_mut(k) {
                *n -= 1;
                if *n == 0 {
                    self.addresses.remove(k);
                    facts.address_taken.remove(k);
                }
            }
        }
        for k in &f.pinned_refs {
            if let Some(users) = self.pinned_users.get_mut(k) {
                users.remove(key);
            }
        }
    }

    fn count_static(&mut self, program: &Program, data: &StaticData) {
        for (_, target) in &data.relocs {
            if let Const::Func(f) = target {
                let key = &program.funcs[f.0 as usize].symbol;
                *self.addresses.entry(key.clone()).or_default() += 1;
            }
        }
    }
}

fn is_exported(f: &velt_vir::vir::Function) -> bool {
    f.linkage == velt_vir::vir::Linkage::Export
}

/// The functions `f` calls or takes the address of, by index, each once.
fn refs(f: &velt_vir::vir::Function) -> Box<[u32]> {
    let mut to: Vec<u32> = facts::references(f).into_iter().map(|(f, _)| f).collect();
    to.sort_unstable();
    to.dedup();
    to.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_vir::vir::{
        BasicBlock, FuncId, Function, Linkage, Local, Operand, Place, Rvalue, Stmt, Terminator, Ty,
    };

    /// A program of functions `f0`, `f1`, …, each taking the address of those of its list. The
    /// first is exported.
    fn program(refs: &[Vec<u32>]) -> Program {
        let function = |(i, to): (usize, &Vec<u32>)| {
            let linkage = match i {
                0 => Linkage::Export,
                _ => Linkage::Internal,
            };
            let mut f = Function::new(format!("f{i}"), vec![], Ty::Unit, linkage);
            let stmt = |&to: &u32| {
                let op = Operand::Const(Const::Func(FuncId(to)), Ty::Ptr);
                Stmt::Assign(Place::local(Local(0)), Rvalue::Use(op))
            };
            f.locals.push(velt_vir::vir::LocalDecl::new(Ty::Ptr, None));
            f.blocks.push(BasicBlock {
                stmts: to.iter().map(stmt).collect(),
                term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
            });
            f
        };
        Program {
            funcs: refs.iter().enumerate().map(function).collect(),
            ..Program::default()
        }
    }

    /// The functions nothing reaches, told by the references kept from version to version, are
    /// those a walk over the whole program finds, whatever calls an edit adds, takes away or
    /// closes to a circle.
    #[test]
    fn the_kept_references_tell_what_is_unused_as_the_whole_program_does() {
        let mut state = 1u64;
        let mut random = move |below: usize| {
            state = (state.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
            (state >> 33) as usize % below
        };
        let mut refs: Vec<Vec<u32>> = vec![vec![1, 2], vec![3], vec![], vec![1], vec![5], vec![4]];
        let first = program(&refs);
        let mut facts = Facts::of(&first);
        let mut kept = Kept::of(&first, &facts);
        let (mut asked, mut lost) = (0, 0);
        for _ in 0..200 {
            let mut changed = vec![];
            for _ in 0..1 + random(2) {
                if refs.len() < 24 && random(4) == 0 {
                    changed.push(refs.len());
                    refs.push(vec![]);
                }
                let i = random(refs.len());
                let to = random(refs.len()) as u32;
                match refs[i].iter().position(|&r| r == to) {
                    Some(at) => drop(refs[i].remove(at)),
                    None if refs[i].len() > 2 => drop(refs[i].pop()),
                    None => refs[i].push(to),
                }
                changed.push(i);
            }
            let now = program(&refs);
            let changed = Changes {
                funcs: changed,
                ..Changes::default()
            };
            let change = (kept.change(&facts, &now, &changed)).expect("only functions changed");
            let whole = facts::unused(&now);
            let told = change.unused.as_ref().unwrap_or(&facts.unused);
            assert_eq!(*told, whole, "{refs:?}");
            asked += usize::from(change.unused.is_some());
            lost += usize::from(whole.difference(&facts.unused).next().is_some());
            kept.apply(&mut facts, &now, change);
        }
        assert!(asked > 100 && lost > 20, "{asked} asked, {lost} lost one");
    }
}
