//! What a session keeps of the running version between saves, so that a version of which only some
//! functions changed is compared by those alone: the spellings of its types and statics, and
//! indexes over its [`Facts`]. [`Kept::change`] decides what [`classify`] of the whole facts would,
//! or gives up (`None`) where more than functions and new entries at the end of the program's
//! tables changed.
//!
//! [`classify`]: super::classify::classify

use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHashSet, FxHasher};
use velt_vir::fingerprint::{Canon, Fingerprint, Mode, Names};
use velt_vir::vir::{AggId, AggLayout, Const, FuncId, Program, StaticData, StaticId};
use velt_vir::Changed;

use super::classify::{self, Decision};
use super::facts::{self, Facts, FunctionFacts};
use super::left::Left;
use super::roles;

/// See the module docs.
pub(crate) struct Kept {
    names: Names,
    /// The key of each function, by index.
    keys: Vec<String>,
    /// A hash of each aggregate and each static as the program has it, to see that they are the
    /// ones the running version has.
    aggs: Vec<u64>,
    statics: Vec<u64>,
    /// The cycle collector's lists of types ([`StaticData::is_glue_list`]), by index, with the functions each
    /// names. The one static that may be another in a version that is compared by its functions: `main` gave the
    /// collector the list it had at the start, and no other code names it.
    lists: FxHashMap<usize, Vec<FuncId>>,
    /// How many functions and statics take each key's address ([`Facts::address_taken`]).
    addresses: FxHashMap<String, u32>,
    /// The functions each function refers to, by index ([`refs`]).
    refs: Vec<Box<[u32]>>,
    /// The functions that refer to each pinned one ([`FunctionFacts::pinned_refs`]).
    pinned_users: FxHashMap<String, FxHashSet<String>>,
    /// The functions whose address nothing takes any more, since this was asked last ([`Self::no_longer_taken`]).
    dropped: Vec<String>,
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
    /// Which of [`Kept::lists`] are others now.
    lists: Vec<usize>,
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

    /// The functions of the program's own whose address the running version, whose facts are `facts`, took and that
    /// the next one has no use for.
    pub fn given_away(&self, facts: &Facts) -> Vec<String> {
        // (Most saves leave none: then the functions of the program aren't gone through.)
        let new = |k: &&String| !facts.unused.contains(*k);
        let Some(unused) = self.unused.as_ref().filter(|u| u.iter().any(|k| new(&k))) else {
            return vec![];
        };
        classify::given_away(facts, &|k| unused.contains(k))
            .cloned()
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
    /// What to keep of `program`, the running version, whose facts are `facts` and whose functions
    /// refer to `refs` ([`super::running::Running::keep`]).
    pub fn of(program: &Program, facts: &Facts, refs: Vec<Box<[u32]>>) -> Kept {
        let mut kept = Kept {
            names: Canon::new(program, Mode::HotReload).into_names(),
            keys: program.funcs.iter().map(|f| f.symbol.clone()).collect(),
            aggs: program.aggs.iter().map(agg_hash).collect(),
            statics: program.statics.iter().map(static_hash).collect(),
            lists: FxHashMap::default(),
            addresses: FxHashMap::default(),
            refs,
            pinned_users: FxHashMap::default(),
            dropped: vec![],
        };
        for (i, data) in program.statics.iter().enumerate() {
            kept.count_static(program, i, data);
        }
        for (key, f) in &facts.funcs {
            kept.add(key, f);
        }
        kept
    }

    /// The functions whose address the versions since the last call took no more.
    pub fn no_longer_taken(&mut self) -> Vec<String> {
        std::mem::take(&mut self.dropped)
    }

    /// The contents of static `i` of the running version, as `Facts::tables` has them.
    pub fn static_print(&self, i: usize) -> Fingerprint {
        self.names.static_fingerprint(StaticId(i as u32))
    }

    /// Compare `program`, of which what isn't `changed` is as in the running version, with
    /// that version, whose facts are `facts`. `None`: something this doesn't follow changed, and
    /// this is of no more use.
    pub fn change(
        &mut self,
        facts: &Facts,
        program: &Program,
        changed: &Changed,
        left: &Left,
    ) -> Option<Change> {
        let known = self.keys.len();
        if program.funcs.len() < known {
            return None;
        }
        let lists = self.other_statics(program, changed)?;
        let mut at: Vec<usize> = changed.functions.clone();
        at.extend(known..program.funcs.len());
        at.sort_unstable();
        at.dedup();
        // An index is one function's for good; its key could still get a repeated symbol's suffix.
        let others = || (self.keys.iter().zip(&program.funcs)).any(|(key, f)| f.symbol != *key);
        debug_assert!(
            changed.symbols || !others(),
            "ICE: another symbol nobody told"
        );
        if changed.symbols && others() {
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
        let canon = Canon::resume(program, Mode::HotReload, std::mem::take(&mut self.names));
        let (mut funcs, mut now) = (vec![], vec![]);
        for &i in &at {
            // (Put away where an earlier save changed it, whose version was not taken in.)
            let func = &*program.funcs[i].whole();
            let (f, _) =
                facts::function_facts(program, &canon, &facts::PinnedStatics::of_some(), i, func);
            let kept =
                (facts.funcs.get(&func.symbol)).is_some_and(|o| o.fingerprint == f.fingerprint);
            if makes_state(i) && !kept {
                return None;
            }
            let state = facts::state_passed(func);
            // The first function that reaches module state, or another descriptor.
            if state.is_some() && state != desc {
                return None;
            }
            funcs.push((i, func.symbol.clone(), f, state.is_some()));
            now.push(refs(func));
        }
        // One that is called otherwise, and by name alone, gets another slot: its callers are looked for in the
        // whole program.
        let other = |(_, k, f, _): &(usize, String, FunctionFacts, bool)| {
            left.is_called_otherwise(facts, k, &f.signature) && left.shares_slot(facts, k).is_none()
        };
        if funcs.iter().any(other) {
            return None;
        }
        // Another reference, a new function or a new table: what is reached may be another.
        let others = program.funcs.len() > known
            || program.statics.len() > self.statics.len()
            || !lists.is_empty()
            || at.iter().zip(&now).any(|(&i, now)| self.refs[i] != *now);
        let refs_now = |i: usize| {
            let refs = match at.binary_search(&i) {
                Ok(n) => &now[n],
                Err(_) => &self.refs[i],
            };
            refs.iter().copied()
        };
        let unused = others.then(|| facts::unused_by(program, refs_now));
        let added = facts::added(program, &canon, self.aggs.len(), self.statics.len());
        let mut change = Change {
            refs: now,
            unused,
            decision: Decision::Swap(vec![]),
            names: canon.into_names(),
            funcs,
            lists,
        };
        let new = (change.funcs.iter()).map(|(_, k, f, _)| (k.as_str(), &f.signature));
        let new: FxHashMap<&str, &facts::Signature> = new.collect();
        change.decision = match left.change(|k| new.get(k).copied(), &added.0, &added.1) {
            Some(why) => Decision::Restart(why),
            None => self.decide(facts, &change, left),
        };
        Some(change)
    }

    /// Which of the running version's statics are others in `program`, if they are [`Self::lists`] alone, and its
    /// aggregates and statics are the first ones of `program`.
    fn other_statics(&self, program: &Program, changed: &Changed) -> Option<Vec<usize>> {
        let agg = |i: usize| {
            self.aggs
                .get(i)
                .is_none_or(|h| *h == agg_hash(&program.aggs[i]))
        };
        let data = |i: usize| {
            let had = self.statics.get(i);
            had.is_none_or(|h| *h == static_hash(&program.statics[i]))
        };
        let list = |i: usize| self.lists.contains_key(&i) && program.statics[i].is_glue_list();
        let same = program.aggs.len() >= self.aggs.len()
            && program.statics.len() >= self.statics.len()
            && changed.aggs.iter().all(|&i| agg(i))
            && changed.statics.iter().all(|&i| data(i) || list(i));
        debug_assert!(
            !same
                || (0..self.aggs.len()).all(agg)
                    && (0..self.statics.len()).all(|i| data(i) || changed.statics.contains(&i)),
            "ICE: another table nobody told"
        );
        let others = changed.statics.iter().copied().filter(|&i| !data(i));
        same.then(|| others.collect())
    }

    /// `classify` of the running version and `change`, in its order. Functions, types and statics
    /// were only added, and the module state is the same, so no layout, table or state was lost. A
    /// function no longer used is still in the program (`Facts::unused`).
    fn decide(&self, facts: &Facts, change: &Change, left: &Left) -> Decision {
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
            let shared = left.shares_slot(facts, k).unwrap_or(classify::Shared::Held);
            return Decision::Restart(classify::other_signature(k, shared));
        }
        if edited.iter().any(|k| facts.main.contains(*k)) {
            return Decision::Restart(classify::MAIN_CHANGED.into());
        }
        let gone = |k: &str| (change.unused.as_ref()).is_some_and(|u| u.contains(k));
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
        facts.leaving.clear();
        for (_, key, ..) in &change.funcs {
            if let Some(old) = facts.funcs.remove(key) {
                self.remove(facts, key, &old);
            }
        }
        self.names = change.names;
        let canon = Canon::resume(program, Mode::HotReload, std::mem::take(&mut self.names));
        for (i, layout) in program.aggs.iter().enumerate().skip(self.aggs.len()) {
            facts.add_layout(&canon, AggId(i as u32), layout);
            self.aggs.push(agg_hash(layout));
        }
        for (i, data) in program.statics.iter().enumerate().skip(self.statics.len()) {
            facts.add_static(program, &canon, StaticId(i as u32));
            self.count_static(program, i, data);
            self.statics.push(static_hash(data));
            take_addresses(facts, program, data);
        }
        for i in change.lists {
            for f in self.lists.remove(&i).unwrap_or_default() {
                self.leave_address(facts, &program.funcs[f.0 as usize].symbol);
            }
            let data = &program.statics[i];
            self.count_static(program, i, data);
            self.statics[i] = static_hash(data);
            take_addresses(facts, program, data);
        }
        self.names = canon.into_names();
        self.keys.resize(program.funcs.len(), String::new());
        self.refs.resize(program.funcs.len(), Box::default());
        if let Some(unused) = change.unused {
            facts.unused = unused;
        }
        for ((i, key, f, state), refs) in change.funcs.into_iter().zip(change.refs) {
            self.refs[i] = refs;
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
            self.leave_address(facts, k);
        }
        for k in &f.pinned_refs {
            if let Some(users) = self.pinned_users.get_mut(k) {
                users.remove(key);
            }
        }
    }

    /// One less takes the address of `key`.
    fn leave_address(&mut self, facts: &mut Facts, key: &str) {
        if let Some(n) = self.addresses.get_mut(key) {
            *n -= 1;
            if *n == 0 {
                self.addresses.remove(key);
                facts.address_taken.remove(key);
                self.dropped.push(key.to_string());
            }
        }
    }

    /// Notes what `data`, the program's static `i`, takes the address of.
    fn count_static(&mut self, program: &Program, i: usize, data: &StaticData) {
        for f in functions(data) {
            let key = &program.funcs[f.0 as usize].symbol;
            *self.addresses.entry(key.clone()).or_default() += 1;
        }
        if data.is_glue_list() {
            self.lists.insert(i, functions(data).collect());
        }
    }
}

/// The functions `data` points at, one for each time.
fn functions(data: &StaticData) -> impl Iterator<Item = FuncId> + '_ {
    data.relocs.iter().filter_map(|(_, target)| match target {
        Const::Func(f) => Some(*f),
        _ => None,
    })
}

/// Notes in `facts` that `data` takes the address of functions.
fn take_addresses(facts: &mut Facts, program: &Program, data: &StaticData) {
    let keys = functions(data).map(|f| program.funcs[f.0 as usize].symbol.clone());
    facts.address_taken.extend(keys);
}

/// The functions `f` calls or takes the address of, by index, each once.
pub(super) fn refs(f: &velt_vir::vir::Function) -> Box<[u32]> {
    refs_of(facts::references(f))
}

/// The functions in `references`, each once.
pub(super) fn refs_of(references: Vec<(u32, bool)>) -> Box<[u32]> {
    let mut to: Vec<u32> = references.into_iter().map(|(f, _)| f).collect();
    to.sort_unstable();
    to.dedup();
    to.into()
}

fn agg_hash(layout: &AggLayout) -> u64 {
    let mut h = FxHasher::default();
    (&layout.name, layout.size, layout.align).hash(&mut h);
    layout.fields.hash(&mut h);
    h.finish()
}

fn static_hash(data: &StaticData) -> u64 {
    let mut h = FxHasher::default();
    (&data.bytes, data.align, data.mutable, data.address_free).hash(&mut h);
    (&data.symbol, data.c_global, data.position).hash(&mut h);
    for (at, target) in &data.relocs {
        let (kind, id) = match target {
            Const::Static(s) => (0, s.0),
            Const::Func(f) => (1, f.0),
            Const::Extern(e) => (2, e.0),
            _ => (3, 0),
        };
        (at, kind, id).hash(&mut h);
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::super::running::Running;
    use super::*;
    use velt_vir::vir::{
        BasicBlock, Function, Linkage, Local, Operand, Place, Rvalue, Stmt, Terminator, Ty,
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
        let mut running = Running::of(&first);
        let mut kept = running.keep(&first).expect("it is the one");
        let mut facts = running.facts;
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
            let change = (kept.change(
                &facts,
                &now,
                &Changed::functions_of(&now, changed.clone()),
                &Left::default(),
            ))
            .expect("only functions changed");
            let whole = facts::unused(&now);
            let told = change.unused.as_ref().unwrap_or(&facts.unused);
            assert_eq!(*told, whole, "{refs:?}");
            asked += usize::from(change.unused.is_some());
            lost += usize::from(whole.difference(&facts.unused).next().is_some());
            kept.apply(&mut facts, &now, change);
        }
        assert!(asked > 100 && lost > 20, "{asked} asked, {lost} lost one");
    }

    /// The cycle collector's list, `program`'s one static, with an entry for each of `of`.
    fn with_list(refs: &[Vec<u32>], of: &[u32]) -> Program {
        let mut p = program(refs);
        let mut bytes = vec![0u8; 8 + of.len() * 16];
        bytes[..8].copy_from_slice(&(of.len() as u64).to_le_bytes());
        let entry = |(i, &f): (usize, &u32)| (8 + i as u32 * 16, Const::Func(FuncId(f)));
        p.statics.push(StaticData {
            bytes,
            align: 8,
            address_free: true,
            relocs: of.iter().enumerate().map(entry).collect(),
            ..StaticData::default()
        });
        p
    }

    /// A version whose list of what the cycle collector looks through is another is compared by its functions
    /// like any other, and what is known after it is what a comparison of the whole programs gives: entries come,
    /// go and change places. Of any other static that is another, nothing is told.
    #[test]
    fn another_list_for_the_cycle_collector_is_compared_as_the_whole_programs_are() {
        let mut state = 7u64;
        let mut random = move |below: usize| {
            state = (state.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
            (state >> 33) as usize % below
        };
        let mut refs: Vec<Vec<u32>> = vec![vec![1], vec![2], vec![], vec![4], vec![], vec![]];
        let mut list = vec![3, 5];
        let first = with_list(&refs, &list);
        let mut running = Running::of(&first);
        let mut kept = running.keep(&first).expect("it is the one");
        let mut facts = running.facts;
        let (mut came, mut went) = (0, 0);
        for _ in 0..200 {
            let i = random(refs.len());
            let mut changed = vec![i];
            if refs.len() < 20 && random(3) == 0 {
                changed.push(refs.len());
                refs.push(vec![]);
            }
            refs[i] = vec![random(refs.len()) as u32];
            match random(4) {
                0 if list.len() > 1 => drop(list.remove(random(list.len()))),
                1 => list.push(random(refs.len()) as u32),
                2 => list.reverse(),
                _ => {}
            }
            let now = with_list(&refs, &list);
            let whole = Facts::update(&facts, &now, &changed);
            let left = Left::default();
            let decision = left.classify(&facts, &whole, false, &[]);
            let of = Changed::functions_of(&now, changed);
            let change = kept.change(&facts, &now, &of, &left);
            let change = change.expect("the list alone is another");
            assert_eq!(change.decision, decision, "{refs:?} {list:?}");
            let was = facts.address_taken.clone();
            kept.apply(&mut facts, &now, change);
            assert!(facts == whole, "{refs:?} {list:?}");
            came += usize::from(facts.address_taken.difference(&was).next().is_some());
            went += usize::from(was.difference(&facts.address_taken).next().is_some());
        }
        assert!(came > 20 && went > 20, "{came} came, {went} went");
        // The same words, but not the list.
        let mut other = with_list(&refs, &list);
        other.statics[0].address_free = false;
        let none = Changed::functions_of(&other, vec![]);
        let left = Left::default();
        assert!(kept.change(&facts, &other, &none, &left).is_none());
    }
}
