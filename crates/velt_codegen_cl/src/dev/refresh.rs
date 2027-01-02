//! A version whose module-level initializers changed, but not what they initialize (the slots, their
//! names and types), takes over the running block: which initializers run again, and how the program
//! hears of it (docs/internals/design/hot-reload.md "Module state").
//!
//! An initializer runs again when the user changed it, or when it read a slot that is made again,
//! itself or in what it called: its value was made of the old one. A constant without a slot is in the
//! code that uses it, so an initializer also runs again when it ran a function that names an edited
//! one though its own text did not change ([`super::DevSession::edited_are`]). What it read and ran,
//! it noted when it did ([`super::notes`]); one that has not come to its end, or left something running
//! that may read more, counts as having read everything the user changed. A closure it only made,
//! which will read the slot when it is called, is no reader: a component stays the one it is when a
//! style it uses changes.
//!
//! That a function's code differs is not enough: with more of std loaded, the same source is
//! compiled otherwise, std's functions among them, and what was made with them would be the
//! program's state thrown away by a save that has nothing to do with it. So both are asked for: other
//! code, and a source that names what the user edited ([`Edited::touched`]).
//!
//! The program runs them at its first access of module state through the new version's descriptor,
//! under the module lock (std/lang/hooks/module_blocks.velt `takeOver`), from the [`Record`] made
//! here. One that throws leaves its slot as it is, and the next version runs it again.
//!
//! An initializer that does nothing is of a slot the program leaves out, as nothing reads it (velt_vir
//! `module_state/unread.rs`). The version that reads it has another, which runs over the slot that was never
//! made. The other way round the value stays. One that throws then, or the one of a slot that is new, leaves the
//! slot without a value, which no code may read: the program stands still there and restarts
//! ([`super::DevSession::stopped`]). Where nobody restarts it behind a swap ([`super::DevSession::restarts_behind`])
//! it restarts at once if the initializer may throw.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rustc_hash::FxHashSet;
use velt_vir::vir::{Const, Function, Operand, Program, StaticId, Terminator};

use super::facts::ModuleState;
use super::{DevSession, State};

/// How much the process may grow while initializers run again, whose old values are kept (std's
/// module_blocks.velt `takeOver`): beyond it the program restarts, which gives them back.
const REPLACED_LIMIT: usize = 512 << 20;

impl DevSession {
    /// The names of the module-level values the last reload made again, for the user.
    pub fn made_again(&self) -> &[String] {
        &self.again
    }

    /// The process's memory now, in bytes: said before a reload, so that the values module-level
    /// initializers replace, which are never freed, are bounded ([`REPLACED_LIMIT`]).
    pub fn memory_is(&mut self, bytes: usize) {
        self.memory = Some(bytes);
    }

    /// What the user edited of the next version, said before its reload; else every function of the
    /// program that differs is taken to be edited in what it uses.
    pub fn edited_are(&mut self, edited: Edited) {
        self.edited = edited;
    }

    /// The closures of the running version, by their names in the source, that the next version may lack,
    /// said before its reload: values of them go on with the code they have.
    pub fn may_leave(&mut self, closures: Vec<String>) {
        self.outdated_may_be(&closures);
        if let Some(running) = &mut self.running {
            running.facts.leaving = closures;
        }
    }

    /// For tests: a reload waits this long after each function it puts in place, so that running
    /// code comes between them.
    pub fn pause_between(&mut self, pause: Duration) {
        self.pause = Some(pause);
    }

    /// What the version `program`, which compiles `keys`, has the running one's block and other
    /// initializers of the slots `changed`, and if its slots are others the ones in `more` besides, does with it: `Err` says why it must restart. `keys` get
    /// what the block is reached through when an initializer runs again.
    pub(super) fn state_over(
        &mut self,
        (program, inits): (&Program, Inits),
        (changed, more): (&[String], Option<&[u32]>),
        block: Option<&ModuleState>,
        keys: &mut Vec<String>,
    ) -> Result<State, String> {
        let mut was_out = std::mem::replace(&mut self.inits, inits).nothing;
        // (With other slots it has a descriptor of its own, which takes the block over whatever runs again.)
        let as_it_is = || match more {
            Some(_) => State::Over(vec![]),
            None => State::Kept,
        };
        let more_slots = more.is_some();
        let more = more.unwrap_or_default();
        was_out.extend(more);
        was_out.extend(self.record.iter().flat_map(Record::never_made));
        let edited = std::mem::take(&mut self.edited);
        let ran = changed.iter().filter(|k| slot_of(k).is_none());
        let ran: Vec<&str> = ran.filter(|k| edited.changes(k)).map(|k| &**k).collect();
        let changed = changed
            .iter()
            .filter_map(|k| slot_of(k))
            .chain(more.iter().copied());
        let mut changed: Vec<u32> = changed
            .filter(|s| !self.inits.nothing.contains(s))
            .collect();
        let called = match changed.is_empty() {
            true => vec![],
            false => names(program, block.map(|b| b.desc), &changed),
        };
        let mut called = called.iter();
        // One that did nothing until now has made no value.
        changed.retain(|s| called.next().is_none_or(|n| edited.touches(n)) || was_out.contains(s));
        // (With other slots the version's own descriptor is the one that is reached, and what the one before was to run
        // is its to run.)
        let waiting = !changed.is_empty() || more_slots;
        let open = self.record.as_ref().map_or(vec![], |r| r.open(waiting));
        if changed.is_empty() && open.is_empty() && ran.is_empty() {
            return Ok(as_it_is());
        }
        let from = [changed, open].concat();
        let notes = self.notes.as_ref().ok_or("ICE: a version without notes")?;
        let again = notes.made_of(&self.inits.slots, &from, &ran);
        if again.is_empty() {
            return Ok(as_it_is());
        }
        let names = names(program, block.map(|b| b.desc), &again);
        if let Some(name) = names.iter().find(|n| n.starts_with('<')) {
            return Err(format!("{} would run again", name.trim_matches(['<', '>'])));
        }
        if let (Some(name), true) = (names.first(), block.is_some_and(ModuleState::copied)) {
            return Err(format!(
                "`{name}` would be made again, and workers have copies of it"
            ));
        }
        let changed_once = |name: &&String| {
            let name = name.rsplit("::").next().unwrap_or(name);
            edited.changed_once.iter().any(|n| n == name)
        };
        if let Some(name) = names.iter().find(changed_once) {
            return Err(format!(
                "`{name}` would be made again without what top-level statements did to it"
            ));
        }
        let first = again.iter().zip(&names);
        let first: Vec<_> = first.filter(|(slot, _)| was_out.contains(slot)).collect();
        if let Some((_, name)) =
            (first.iter()).find(|(slot, _)| !self.restarts_behind && may_throw(program, slot))
        {
            return Err(format!(
                "`{name}` is made for the first time, and may throw"
            ));
        }
        self.first = first
            .iter()
            .map(|(s, name)| (**s, (*name).clone()))
            .collect();
        if let Some(now) = self.memory {
            let first = *self.replaced_from.get_or_insert(now);
            if now > first.saturating_add(REPLACED_LIMIT) {
                return Err("reclaiming the memory of replaced module-level values".into());
            }
        }
        let mut users = block.map_or(vec![], |b| b.users.clone());
        users.retain(|u| !keys.contains(u));
        keys.extend(users);
        keys.sort();
        // For the user, one that was never made isn't made again.
        let made = |slot: &u32| !was_out.contains(slot);
        let names = again.iter().zip(names).filter(|(slot, _)| made(slot));
        self.again = names.map(|(_, name)| name).collect();
        Ok(State::Over(again))
    }

    /// The version with the descriptor at `desc` takes over the block of the one at `before` and
    /// runs the initializers of `again` over it.
    pub(super) fn run_again(
        &mut self,
        again: &[u32],
        before: usize,
        desc: usize,
    ) -> Result<Told, String> {
        let mut runs = vec![];
        for &slot in again {
            let key = format!("{}{slot}", velt_vir::SLOT_INIT);
            let (_, code) = self
                .slots
                .get(&key)
                .ok_or("ICE: a slot without initializer")?;
            let first = self.first.iter().any(|(s, _)| *s == slot);
            runs.push((slot, *code, first));
        }
        if let Some(notes) = &mut self.notes {
            again.iter().for_each(|&slot| notes.again(slot));
        }
        let word = (self.refresh_word())
            .ok_or("ICE: a descriptor without the word of the initializers to run")?;
        let last = self.record.as_ref();
        let from = last.map_or(before, Record::from);
        let record = Record::new(last, desc, from, &runs);
        let words = record.words;
        self.record = Some(record);
        Ok(Told { word, words })
    }

    /// A caller that restarts the program where [`Self::stopped`] or [`Self::gone_that_runs`] says so.
    pub fn restarts_behind(&mut self, does: bool) {
        self.restarts_behind = does;
        if let Some(running) = &mut self.running {
            running.facts.notes_gone = does;
        }
    }

    /// The module-level value whose initializer threw the first time it ran, if the program stands still for want
    /// of it: it can only restart.
    pub fn stopped(&self) -> Option<&str> {
        let slot = self
            .record
            .as_ref()
            .filter(|r| r.stopped())?
            .never_made()
            .next()?;
        let named = self.first.iter().find(|(s, _)| *s == slot);
        Some(named.map_or("a module-level value", |(_, name)| name))
    }

    /// May the program stand still yet ([`Self::stopped`])? Not once it has run all it makes for the first time.
    pub fn may_stop(&self) -> bool {
        (self.record.as_ref()).is_some_and(|r| r.never_made().next().is_some())
    }

    /// The version with the descriptor at `desc` makes a block of its own. The records end there:
    /// code of an earlier version that never reached module state gets a block of its own version, whose
    /// layout is its own, and not the one of the version before it.
    pub(super) fn own_block(&mut self, desc: usize) -> Option<Told> {
        let words = Record::new(None, desc, 0, &[]).words;
        Some(Told {
            word: self.refresh_word()?,
            words,
        })
    }

    /// Points the slots of `program`'s functions, in this `order`, at their new `code`; `reload`: a program
    /// may run meanwhile.
    pub(super) fn put_in_place(
        &self,
        program: &Program,
        code: &[Option<usize>],
        order: Vec<usize>,
        told: Option<Told>,
        reload: bool,
    ) {
        let store = |i: usize| {
            let (slot, _) = self.slots.get(&program.funcs[i].symbol)?;
            Some((slot, code[i]?))
        };
        let stores: Vec<_> = order.into_iter().filter_map(store).collect();
        let pause = self.pause.filter(|_| reload);
        Told::around(told, || {
            for &(slot, code) in &stores {
                match reload {
                    true => slot.set(code as *const u8),
                    false => slot.starts_with(code as *const u8),
                }
                if let Some(pause) = pause {
                    std::thread::sleep(pause);
                }
            }
        });
    }

    fn refresh_word(&self) -> Option<&'static AtomicU64> {
        let id = velt_vir::tls::stable_id(velt_vir::REFRESH);
        self.static_atomics.get(&id).copied()
    }
}

/// What the program finds of a version that reaches module state through a descriptor of its own.
pub(super) struct Told {
    word: &'static AtomicU64,
    words: &'static [AtomicU64],
}

impl Told {
    /// `put` puts the version's functions in place, one after the other. Whoever reaches its
    /// descriptor meanwhile waits for the last of them ([`until_in_place`]): an initializer that ran
    /// before would call an old one, and what it made of it would stay. So `put` does nothing that
    /// waits for the program, and the wait ends with it however it ends.
    pub fn around(told: Option<Told>, put: impl FnOnce()) {
        struct InPlace(Option<Told>);
        impl Drop for InPlace {
            fn drop(&mut self) {
                if let Some(told) = &self.0 {
                    told.words[IN_PLACE].store(1, Ordering::Release);
                }
            }
        }
        if let Some(told) = &told {
            let address = told.words.as_ptr() as u64;
            told.word.store(address, Ordering::Release);
        }
        let _in_place = InPlace(told);
        put();
    }
}

/// What the program calls with the last version's record before it makes or takes over a block
/// (module_blocks.velt `newBlock`): comes back when that version's functions are in place, and gives
/// the processor away meanwhile. Never where the program stands still ([`Record::stopped`]).
extern "C" fn until_in_place(record: *const [AtomicU64; HEAD]) {
    // SAFETY: the program passes the record it found in the word ([`Told`]), which is never freed.
    let words = unsafe { &*record };
    while words[IN_PLACE].load(Ordering::Acquire) == 0 {
        std::thread::yield_now();
    }
    while words[RUNNING].load(Ordering::Acquire) == STOPPED {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What the user changed from one version to the next, by the names in the source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edited {
    /// The functions whose own text differs, with their module (`greet`, `ui/user::User.greet`). An
    /// initializer that ran one keeps its value.
    pub functions: Vec<String>,
    /// The constants, types and classes that differ, those that name one of them, and the functions
    /// and methods that name any of these (`GAP`, `Theme`, `User.greet`): what may make
    /// another value than before. `None`: that isn't known.
    pub touched: Option<Vec<String>>,
    /// The module-level variables that the running version's top-level statements changed, which won't do it
    /// again to one that is made again.
    pub changed_once: Vec<String>,
}

impl Edited {
    /// Nothing: the version is of the same sources.
    pub fn nothing() -> Edited {
        Edited {
            functions: vec![],
            touched: Some(vec![]),
            changed_once: vec![],
        }
    }

    /// Does the function with this key, whose code differs, make other values for what the user
    /// changed but in its own text?
    fn changes(&self, key: &str) -> bool {
        // Std names nothing of the program's, and its functions differ with what is loaded of it.
        if key.starts_with(STD) || key.starts_with("_G") || is_of(key, &self.functions) {
            return false;
        }
        let shown = super::roles::display(key);
        let name = source_name(&shown);
        self.touches(name.rsplit("::").next().unwrap_or(name))
    }

    /// Is what is called `name` in its module, or the class it is of, one of [`Self::touched`]?
    fn touches(&self, name: &str) -> bool {
        let Some(touched) = &self.touched else {
            return true;
        };
        // A module's top-level statements are called by their file.
        let name = if name.starts_with('<') { "<" } else { name };
        let class = |n: &str| n.split('.').next() == Some(name) && !name.contains('.');
        let whole = name.split('.').next();
        (touched.iter()).any(|t| t == name || Some(&**t) == whole || class(t))
    }
}

/// Std's functions' keys.
const STD: &str = "_V3std";

/// What the source calls the function `shown` (`ui/user::User.greet`), whatever closure of it that is;
/// of a method of a type with type arguments, the type (`Box` of `Box<i64>.get`). What has no name in the source is
/// called by the compiler (`ui/user::<destructured 6>`, the value a pattern takes apart).
fn source_name(shown: &str) -> &str {
    let name = shown.split("::{closure#").next().unwrap_or(shown);
    let mut args = name.match_indices('<');
    let first = args.find(|(at, _)| !name[*at..].starts_with(TAKEN_APART));
    first.map_or(name, |(at, _)| &name[..at])
}

/// How the name begins of a value that a pattern takes apart.
const TAKEN_APART: &str = "<destructured ";

/// Is the function with this key one of `functions` (`greet`, `ui/user::User.greet`), or in one?
pub(crate) fn is_of(key: &str, functions: &[String]) -> bool {
    let shown = super::roles::display(key);
    let name = source_name(&shown);
    functions.iter().any(|f| f == name)
}

/// The initializers of a version.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Inits {
    /// Their slots, in order.
    slots: Vec<u32>,
    /// Those of them that do nothing.
    nothing: FxHashSet<u32>,
}

impl Inits {
    pub fn of(program: &Program) -> Inits {
        let all: Vec<usize> = (0..program.funcs.len()).collect();
        Inits::default().but_for(program, &all)
    }

    /// Those of `program`, which has these but for its functions `at`.
    pub fn but_for(&self, program: &Program, at: &[usize]) -> Inits {
        let mut now = self.clone();
        for f in at.iter().map(|&i| &program.funcs[i]) {
            let Some(slot) = slot_of(&f.symbol) else {
                continue;
            };
            if let Err(before) = now.slots.binary_search(&slot) {
                now.slots.insert(before, slot);
            }
            match nothing(&f.whole()) {
                true => now.nothing.insert(slot),
                false => now.nothing.remove(&slot),
            };
        }
        now
    }
}

/// Does `f` do nothing?
fn nothing(f: &Function) -> bool {
    match &f.blocks[..] {
        [b] => b.stmts.is_empty() && matches!(b.term, Terminator::Return(_)),
        _ => false,
    }
}

/// May the initializer of `slot` throw? Such a one asks whether a reload runs it (velt_vir
/// `module_slot.rs`).
fn may_throw(program: &Program, slot: &u32) -> bool {
    let word = Some(velt_vir::tls::stable_id(velt_vir::REFRESH));
    let init = (program.funcs.iter()).find(|f| slot_of(&f.symbol) == Some(*slot));
    init.is_some_and(|f| {
        let f = f.whole();
        let statics = velt_vir::fingerprint::operands(&f).into_iter();
        let mut statics = statics.filter_map(|o| match o {
            Operand::Const(Const::Static(s), _) => program.statics.get(s.0 as usize),
            _ => None,
        });
        statics.any(|s| s.mutable == word)
    })
}

/// The slot whose initializer the function with this key is.
pub(crate) fn slot_of(key: &str) -> Option<u32> {
    key.strip_prefix(velt_vir::SLOT_INIT)?.parse().ok()
}

/// What the program reads of a record, in words: the record before it, the descriptor, the one
/// whose block it takes over, whether the initializers run now, whether the one that ran threw, how
/// many there are, the address of [`until_in_place`], whether every function of the version is in place,
/// and for each initializer its slot, its function and what became of it (module_blocks.velt `R_PREV` …).
const HEAD: usize = 8;
const IN_PLACE: usize = 7;
const RUNNING: usize = 3;
const STOPPED: u64 = 2;
const RUN: usize = 3;
const NOT_RUN: u64 = 0;
const THREW: u64 = 2;
/// Not run, and the slot has no value.
const FIRST: u64 = 3;

/// The initializers one version runs again. Never freed: the program reads it at any time.
pub(crate) struct Record {
    words: &'static [AtomicU64],
}

impl Record {
    /// The record of the version with the descriptor at `desc`, which takes over the block of the
    /// one at `from` and runs `runs` (slot, its initializer's address, whether the slot has no value), after `prev`.
    pub fn new(
        prev: Option<&Record>,
        desc: usize,
        from: usize,
        runs: &[(u32, usize, bool)],
    ) -> Record {
        let prev = prev.map_or(0, Record::address);
        let mut words = vec![
            prev as u64,
            desc as u64,
            from as u64,
            0,
            0,
            runs.len() as u64,
            until_in_place as extern "C" fn(*const [AtomicU64; HEAD]) as usize as u64,
            0,
        ];
        for &(slot, code, first) in runs {
            let state = if first { FIRST } else { NOT_RUN };
            words.extend([u64::from(slot), code as u64, state]);
        }
        let words: Vec<AtomicU64> = words.into_iter().map(AtomicU64::new).collect();
        Record {
            words: Box::leak(words.into_boxed_slice()),
        }
    }

    pub fn address(&self) -> usize {
        self.words.as_ptr() as usize
    }

    fn runs(&self) -> impl Iterator<Item = (u32, u64)> + '_ {
        (self.words[HEAD..].as_chunks::<RUN>().0.iter()).map(|[slot, _, state]| {
            let slot = slot.load(Ordering::Relaxed) as u32;
            (slot, state.load(Ordering::Acquire))
        })
    }

    /// Has the program taken the block over? (Its first initializer runs before any other does.)
    pub fn reached(&self) -> bool {
        let ran = |s| s != NOT_RUN && s != FIRST;
        self.words[RUNNING].load(Ordering::Acquire) != 0 || self.runs().any(|(_, s)| ran(s))
    }

    /// Does the program stand still, as the first of [`Self::never_made`] threw?
    pub fn stopped(&self) -> bool {
        self.words[RUNNING].load(Ordering::Acquire) == STOPPED
    }

    /// The slots without a value whose initializers have not run to their end.
    pub fn never_made(&self) -> impl Iterator<Item = u32> + '_ {
        self.runs()
            .filter(|(_, s)| *s == FIRST)
            .map(|(slot, _)| slot)
    }

    /// The slots whose initializers threw, and with `waiting` those that have not run yet.
    pub fn open(&self, waiting: bool) -> Vec<u32> {
        (self.runs())
            .filter(|&(_, s)| s == THREW || waiting && (s == NOT_RUN || s == FIRST))
            .map(|(slot, _)| slot)
            .collect()
    }

    /// The descriptor whose block the next version takes over: this one, or the one before while
    /// the program has not reached this one.
    pub fn from(&self) -> usize {
        let at = if self.reached() { 1 } else { 2 };
        self.words[at].load(Ordering::Relaxed) as usize
    }
}

/// The names of `slots` of the block whose descriptor is `desc`. One that holds no value but stands for a
/// module's top-level statements, which may have done anything when they ran, is in angle brackets.
fn names(program: &Program, desc: Option<StaticId>, slots: &[u32]) -> Vec<String> {
    // The descriptor's names, NUL-terminated, in slot order, and the key of each.
    let desc = desc.and_then(|d| program.statics.get(d.0 as usize));
    let of = |offset: u32| {
        let to = desc?.relocs.iter().find_map(|(at, t)| match t {
            Const::Static(s) if *at == offset => program.statics.get(s.0 as usize),
            _ => None,
        });
        Some(&to?.bytes[..])
    };
    let names: Vec<&[u8]> = of(32).map_or(vec![], |n| n.split(|&b| b == 0).collect());
    let keys = of(56).unwrap_or_default().as_chunks::<8>().0;
    let name = |s: &u32| {
        let at = keys
            .iter()
            .position(|key| u64::from_le_bytes(*key) == u64::from(*s))?;
        let name = names.get(at)?;
        Some(String::from_utf8_lossy(name).into_owned())
    };
    slots.iter().filter_map(name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::FuncBuilder;
    use velt_vir::vir::{Function, Rvalue, StaticData, Ty};

    #[test]
    fn a_function_changes_what_it_makes_by_what_its_source_names() {
        let key = velt_vir::mangle::mangle;
        let of = |touched: &[&str]| Edited {
            functions: vec!["ui/user::User.greet".into(), "main".into()],
            touched: Some(touched.iter().map(|t| t.to_string()).collect()),
            changed_once: vec![],
        };
        let edited = of(&["GAP", "Theme", "User.greet", "User.name", "wide"]);
        for name in [
            "GAP",
            "ui/sizes::GAP",
            "wide",
            "wide::{closure#2}",
            "wide<i64>",
            "a::User.name",
            "b::Theme.dark",
            "c::User.greet",
            "User<i64>.age",
        ] {
            assert!(edited.changes(&key(name)), "{name}");
        }
        for name in [
            "ui/user::User.greet",
            "User.age",
            "narrow",
            "main",
            "std/collections/map::GAP",
        ] {
            assert!(!edited.changes(&key(name)), "{name}");
        }
        assert!(!of(&[]).changes(&key("wide")));
        let taken_apart = key("ui/user::<destructured 6>::{closure#0}");
        assert!(of(&["<"]).changes(&taken_apart) && !of(&["b"]).changes(&taken_apart));
        assert!(of(&["<"]).touches("<main.velt>") && !of(&["x"]).touches("<main.velt>"));
        // Not known what: std's own differ for themselves all the same.
        let unknown = Edited::default();
        assert!(unknown.changes(&key("wide")) && unknown.touches("wide"));
        assert!(!unknown.changes(&key("std/collections/map::Map.get")));
    }

    /// What an initializer does is read of its body, put away or not.
    #[test]
    fn a_slot_whose_initializer_is_put_away_is_known() {
        let init = |slot: u32, reads: bool| {
            let mut fb =
                FuncBuilder::internal(&format!("{}{slot}", velt_vir::SLOT_INIT), &[], Ty::Unit);
            let b = fb.block();
            if reads {
                let word = fb.local(Ty::Ptr);
                let asked = Operand::Const(Const::Static(velt_vir::vir::StaticId(0)), Ty::Ptr);
                fb.assign(b, word, Rvalue::Use(asked));
            }
            fb.term(b, Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)));
            fb.finish()
        };
        let mut program = Program {
            funcs: vec![init(3, false), init(7, true)],
            statics: vec![StaticData {
                mutable: Some(velt_vir::tls::stable_id(velt_vir::REFRESH)),
                ..Default::default()
            }],
            ..Default::default()
        };
        for packed in [false, true] {
            assert_eq!(program.funcs.iter().all(Function::is_packed), packed);
            let inits = Inits::of(&program);
            assert_eq!(inits.slots, [3, 7]);
            assert_eq!(inits.nothing, FxHashSet::from_iter([3]));
            assert_eq!([3, 7].map(|s| may_throw(&program, &s)), [false, true]);
            program.funcs.iter_mut().for_each(Function::pack);
        }
    }

    /// A version that is another but for some functions is asked for those alone.
    #[test]
    fn the_initializers_of_a_version_follow_what_it_changed() {
        let init = |slot: u32, nothing: bool| {
            let mut fb =
                FuncBuilder::internal(&format!("{}{slot}", velt_vir::SLOT_INIT), &[], Ty::Unit);
            let b = fb.block();
            if !nothing {
                let l = fb.local(Ty::I64);
                fb.assign(b, l, Rvalue::Use(Operand::Const(Const::int(1), Ty::I64)));
            }
            fb.term(b, Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)));
            fb.finish()
        };
        let first = Program {
            funcs: vec![init(9, true), init(4, false)],
            ..Default::default()
        };
        let mut next = Program {
            funcs: vec![init(9, false), init(4, false), init(6, true)],
            ..Default::default()
        };
        let before = Inits::of(&first);
        assert_eq!(before.but_for(&next, &[0, 2]), Inits::of(&next));
        next.funcs[1] = init(4, true);
        assert_ne!(before.but_for(&next, &[0, 2]), Inits::of(&next));
        assert_eq!(before.but_for(&next, &[0, 1, 2]), Inits::of(&next));
    }
}
