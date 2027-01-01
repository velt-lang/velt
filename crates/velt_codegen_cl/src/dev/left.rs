//! What earlier versions of the session had and the running one hasn't. Something of std's, or made by the
//! compiler, that an edit leaves without a use (the code that copies an `Error`, once no `throw` is left) is
//! no reason to restart: values made before still call it, and the old code stays for them, as the old code of
//! a changed function does (old_code.rs counts both). But a name that comes back must be what it was: old
//! values and old code meet the new under it.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::fingerprint::Fingerprint;
use velt_vir::vir::Program;

use super::classify::{self, Decision, Shared};
use super::facts::{Facts, FunctionFacts, Signature};
use super::roles;
use super::rounds;
use super::running::Running;

/// How each layout of a name is spelled, with its field count ([`Facts::layouts`]).
pub(super) type Layouts = FxHashMap<String, FxHashMap<String, usize>>;
/// The tables of each type, by contents ([`Facts::type_tables`]).
pub(super) type Tables = FxHashMap<String, FxHashSet<Fingerprint>>;

/// See the module docs. By name, as the last version that had it had it.
#[derive(Default)]
pub(super) struct Left {
    signatures: FxHashMap<String, Signature>,
    layouts: Layouts,
    tables: Tables,
    /// The functions whose address an earlier version took and the running one doesn't: a value may call them.
    held: FxHashSet<String>,
    /// What functions of earlier versions that are gone, or others now, call in a loop (`rounds::print`).
    again: FxHashSet<u64>,
}

impl super::DevSession {
    /// How many functions of std's or the compiler's have code that stays for the values that may call it alone:
    /// those the running version hasn't, and those nothing in it reaches.
    pub fn functions_left(&self) -> usize {
        let unused = self.running.iter().flat_map(|r| {
            (r.facts.unused.iter())
                .filter(|k| r.facts.address_taken.contains(*k) && roles::is_of_std(k))
        });
        self.left.signatures.len() + unused.count()
    }

    /// Notes what `before`, the version that ran, had and the running one hasn't.
    pub(super) fn leaves(&mut self, before: Option<Running>) {
        if let (Some(before), Some(now)) = (&before, &self.running) {
            self.left.add(&before.facts, &now.facts);
            self.old_code.left_bytes_are(self.left.bytes());
        }
    }

    /// Every reason `program` has to restart, not only the first. Nothing is changed.
    pub fn reasons(&self, program: &Program) -> Vec<String> {
        let Some(running) = &self.running else {
            return vec![];
        };
        let next = Running::of(program).facts;
        let signature = |key: &str| next.funcs.get(key).map(|f| &f.signature);
        let again = (self.left).change(signature, &next.layouts, &next.type_tables);
        let mut all: Vec<String> = again.into_iter().collect();
        let shares = |key: &str| self.left.shares_slot(&running.facts, key);
        all.extend(classify::reasons(&running.facts, &next, &shares));
        all
    }
}

/// The functions of `program` that call one of `resigned` or take its address, by symbol; not those of `main`,
/// which already ran, and goes on with what it called.
pub(super) fn callers(program: &Program, facts: &Facts, resigned: &[String]) -> Vec<String> {
    if resigned.is_empty() {
        return vec![];
    }
    let is: Vec<bool> = (program.funcs.iter())
        .map(|f| resigned.binary_search(&f.symbol).is_ok())
        .collect();
    let calls = crate::bodies::each(&program.funcs, |f| {
        let refs = super::facts::references(&f.whole());
        refs.iter().any(|(i, _)| is[*i as usize])
    });
    (program.funcs.iter().zip(calls))
        .filter(|(f, calls)| *calls && !facts.main.contains(&f.symbol))
        .map(|(f, _)| f.symbol.clone())
        .collect()
}

impl Left {
    /// What the notes take, which count as the code that stays does (old_code.rs).
    pub fn bytes(&self) -> usize {
        let of = |name: &String, entries: usize| name.len() + 64 * (entries + 1);
        let functions = self.signatures.iter().map(|(k, (ps, ..))| of(k, ps.len()));
        let layouts = (self.layouts.iter())
            .map(|(k, s)| of(k, s.len()) + s.keys().map(String::len).sum::<usize>());
        let tables = self.tables.iter().map(|(k, t)| of(k, t.len()));
        let held = self.held.iter().map(|k| of(k, 0));
        functions
            .chain(layouts)
            .chain(tables)
            .chain(held)
            .sum::<usize>()
            + 16 * self.again.len()
    }

    /// Nothing the running version has takes the address of `keys` any more.
    pub fn no_longer_taken(&mut self, keys: impl IntoIterator<Item = String>) {
        self.held.extend(keys);
    }

    /// `new` takes the place of the running version, whose facts are `old`.
    pub fn add(&mut self, old: &Facts, new: &Facts) {
        let taken = |key: &&String| !new.address_taken.contains(*key);
        self.no_longer_taken(old.address_taken.iter().filter(taken).cloned());
        for (key, f) in &old.funcs {
            let now = new.funcs.get(key);
            if now.is_none() {
                self.signatures.insert(key.clone(), f.signature.clone());
            }
            if now.is_none_or(|now| now.fingerprint != f.fingerprint) {
                self.again.extend(&f.called_again);
            }
        }
        for (name, spellings) in &old.layouts {
            if !new.layouts.contains_key(name) {
                self.layouts.insert(name.clone(), spellings.clone());
            }
        }
        for (name, prints) in &old.type_tables {
            if !new.type_tables.contains_key(name) {
                self.tables.insert(name.clone(), prints.clone());
            }
        }
    }

    /// [`classify`] of `new` after `old`, which runs. It can't follow either where it has a name again, and
    /// otherwise. `callers`: those of the functions of [`Self::resigned`].
    ///
    /// [`classify`]: classify::classify
    pub fn classify(
        &self,
        old: &Facts,
        new: &Facts,
        same_sources: bool,
        callers: &[String],
    ) -> Decision {
        let signature = |key: &str| new.funcs.get(key).map(|f| &f.signature);
        if let Some(why) = self.change(signature, &new.layouts, &new.type_tables) {
            return Decision::Restart(why);
        }
        let shares = |key: &str| self.shares_slot(old, key);
        classify::classify(old, new, same_sources, (&shares, callers))
    }

    /// Why `key`, a function that `old`, which runs, or an earlier version has, can't get a slot of its own where it
    /// is called otherwise: a value may call it, or a promise it made is held, it is known by its code, or a loop that may still run calls it, which
    /// would do so for good ([`super::rounds`]). `None`: only calls that end reach it, by name.
    pub fn shares_slot(&self, old: &Facts, key: &str) -> Option<Shared> {
        // A promise is held for as long as anyone likes, and read as the function gave it.
        let is_async = old.funcs.contains_key(&roles::step_of(key));
        let held = old.address_taken.contains(key) || self.held.contains(key);
        if roles::is_pinned(key) || is_async || held {
            return Some(Shared::Held);
        }
        let key = rounds::print(key);
        let calls = |f: &FunctionFacts| f.called_again.binary_search(&key).is_ok();
        (self.again.contains(&key) || old.funcs.values().any(calls)).then_some(Shared::Again)
    }

    /// Is `key` called otherwise than by what runs, or by the last version that had it?
    pub fn is_called_otherwise(&self, old: &Facts, key: &str, now: &Signature) -> bool {
        let was = (old.funcs.get(key).map(|f| &f.signature)).or_else(|| self.signatures.get(key));
        was.is_some_and(|was| was != now)
    }

    /// The functions of `new` that are called otherwise than before, by name alone: each gets a slot of its own,
    /// and the code that called it goes on with the one it had.
    pub fn resigned(&self, old: &Facts, new: &Facts) -> Vec<String> {
        let mut all: Vec<String> = (new.funcs.iter())
            .filter(|(key, f)| self.is_called_otherwise(old, key, &f.signature))
            .filter(|(key, _)| self.shares_slot(old, key).is_none())
            .map(|(key, _)| key.clone())
            .collect();
        all.sort();
        all
    }

    /// Why a version can't follow that has these: a name is there again, and otherwise.
    pub fn change<'a>(
        &self,
        signature: impl Fn(&str) -> Option<&'a Signature>,
        layouts: &Layouts,
        tables: &Tables,
    ) -> Option<String> {
        let other = (self.signatures.iter())
            .filter(|(key, _)| self.held.contains(*key) || roles::is_pinned(key))
            .filter(|(key, was)| signature(key).is_some_and(|now| now != *was))
            .map(|(key, _)| key)
            .min();
        (classify::other_layout(&self.layouts, layouts, |_| false))
            .or_else(|| classify::other_table(&self.tables, tables))
            .or_else(|| other.map(|key| classify::other_signature(key, Shared::Held)))
    }
}
