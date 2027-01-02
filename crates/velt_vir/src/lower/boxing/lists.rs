//! List types whose lists never change once they are made (`const PRODUCTS = Array.from(…)`, handed to
//! every page): no code writes a list of the type but into one it has just made itself.
//!
//! A module constant that holds such a list may be read by many tasks at once, whatever they do with it
//! (module_state/lasting_class.rs, for objects whose fields never change). For a list that is a
//! question about all code that may have it, by its type: any function that gets a `Product[]` may
//! push to it.
//!
//! A write is what changes the list or an element that lies in it: `xs[i] = v`, `xs[i].n = v`, `push`,
//! `sort`, a shorter length, a list given to a param its function changes. (An element is moved out of a
//! list, and a loop takes one apart, only where nothing else holds it.)
//! It is no write here when the list is
//! - one that the function itself has just made: a local every value of which is a new list
//!   ([`Lists::fresh`]). What the function returns or stores after that is whole, and nobody has
//!   changed it since. In an async function or a generator, which goes on after others had their turn,
//!   the local is also used for nothing but its elements, and returned;
//! - a param the function changes: each call says what it gives to it. Not so for a closure, a method or
//!   a function that is made a value, which are called from where nothing is known of them, nor for an
//!   async function, which goes on when its caller has returned: they write it themselves.
//!
//! A list held as `any` is written by the code of a member called by its name (`x.push(v)`), which is
//! lowered for the types it is called on, and by an index, where the program writes any `any` so.
//!
//! Every function is asked once; a generic one's answer is taken with the types of each instance
//! that is lowered ([`Cx::note_list_writes`]), which std's own (`map`, a `Map`'s lists) are as well.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{self, AdtKind, DefId, TyId, TyKind};

mod body;

use self::body::lists_of;
use super::Boxing;
use crate::lower::record::{self, Say};
use crate::lower::std_defs::not_there::Mark;
use crate::lower::Cx;

/// std's code that writes lists of its own, which it gives to nobody: what a view of a list held as `any` has
/// read of it, and the keys and values of a `Map` or `Set`; the fields of a `Headers`, the pairs of a query, the
/// path's parts as a URL is read, and the long texts of a value that is printed, all of which are texts copied
/// into a list made there, and given out as a copy. (A server has each of these, and would write every `string[]`.)
///
/// Nothing asks whether a file under these names keeps to that: who adds one there, or a function to one, has to see
/// that it changes no list it was given and gives out none it changes. (Golden `lang/constants_appended_to`.)
const OWN_LISTS: [&str; 7] = [
    "std/lang/hooks/extra_keys::",
    "std/lang/hooks/array_view::",
    "std/lang/map/",
    "std/prelude/map::",
    "std/net/http/fetch/headers::",
    "std/net/url/",
    "std/lang/hooks/inspect_layout_",
];

/// std's code that writes what a view or a proxy stands for: it runs only in a program that has one.
const VIEW_WRITES: [&str; 6] = [
    "std/lang/hooks/tuple_view::",
    "std/lang/hooks/array_view::",
    "std/lang/hooks/array_view_original::",
    "std/lang/hooks/any_record::recordViewSetOne",
    "std/lang/hooks/proxy_delete::",
    "std/lang/proxy/view::",
];

/// std's functions behind the members of a list held as `any` (`x.push(v)`).
const ANY_METHODS: &str = "std/lang/hooks/any_array_";

/// std's functions behind `{ ...x }` of what may be a proxy, each of which returns a new list.
const SPREADS: &str = "std/lang/hooks/proxy_spread::proxySpread";

/// std's functions behind `JSON.stringify`, whose bodies are made for each type: they only read the value.
/// (A `toJSON` of the program is a method, which says itself what it writes.)
const JSON_WRITERS: &str = "std/encoding/json/generated::writeJson";

/// The class of a `Record<string, V>`.
const RECORD: &str = "std/prelude/record::Record";

/// How a list is written: elements are put into it (`push`, `xs[i] = v`), or anything else.
type How = u8;
const PUTS: How = 1;
const CUTS: How = 2;

/// What is known of each definition, as it is declared.
#[derive(Default)]
pub(in crate::lower) struct ListWrites {
    /// The list types its code writes.
    types: FxHashMap<DefId, Rc<[(TyId, How)]>>,
    found: FxHashMap<DefId, Rc<Found>>,
    /// How a function writes what the caller gives to a param, or has it written by those it calls.
    params: FxHashMap<(DefId, usize), How>,
}

/// What one body does with lists.
#[derive(Default)]
struct Found {
    /// The types of those it writes.
    types: Vec<(TyId, How)>,
    /// The params it writes, for which each call answers.
    params: FxHashMap<usize, How>,
    /// The lists it gives to a param that the function called may write: one of its own params or one that
    /// is held elsewhere, its type, the function and the param there.
    given: Vec<(Option<usize>, TyId, DefId, usize)>,
    /// The declared functions it makes values of, with their type arguments.
    values: Vec<(DefId, Vec<TyId>)>,
    /// Its calls don't answer for its params.
    apart: bool,
}

impl Cx<'_> {
    /// Does no code write a list of type `t`, or an object of it through an `any`, but one it has just made
    /// (module docs)?
    ///
    /// Of a type that was never asked about the answer is no, and the next pass has the right one: only
    /// a program with a constant that may last is lowered once more for it.
    pub(in crate::lower) fn stays_unwritten(&mut self, t: TyId) -> bool {
        if !self.asks_of_lists() {
            return false;
        }
        self.facts.writes_asked.insert(t);
        self.boxing.unwritten.contains(&t) && !self.boxing.written_after.contains(&t)
    }

    /// Does no code write a field of an object of type `t`, an object type that is no class's? So far as the
    /// program names its fields; a write through an `any` is asked of the types that one holds. Nor is
    /// its count word used for anything but its count. (Whether the very object has extra keys, or a proxy
    /// stands there for one, the walk that marks it looks at: module_state/lasting_deep.rs.)
    pub(in crate::lower) fn object_unwritten(&mut self, t: TyId) -> bool {
        let t = self.ph_rep(t);
        let t = self.canon(t);
        let TyKind::Adt(d, _) = *self.raw_kind(t) else {
            return false;
        };
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return false;
        };
        let plain = a.kind != AdtKind::Class && !a.is_copy && !a.c_type && !a.absent;
        if !plain || a.dispose.is_some() || self.mentions_params(t) {
            return false;
        }
        let quiet = a.fields.iter().all(|f| !f.weak && !f.cell);
        let marked = self.marked(Mark::Freezable, d)
            || self.is_extra_keys(t)
            || self.lock_counted(t)
            || self.weak_capable(t)
            || self.slot_target(t);
        quiet && !marked && self.stays_unwritten(t)
    }

    /// Is there a constant that may hold a list, in a field or a function too?
    pub(in crate::lower) fn asks_of_lists(&mut self) -> bool {
        if self.jit || self.has_isolates() || !self.executor_loaded() {
            return false;
        }
        if self.lists_asked.is_none() {
            let state = self.hir.module_state();
            self.lists_asked = Some(state.is_some_and(|m| !m.slots.is_empty()));
        }
        self.lists_asked == Some(true)
    }

    /// Notes what instance `def<targs>`, which is being lowered, writes.
    pub(in crate::lower) fn note_list_writes(&mut self, def: DefId, targs: &[TyId]) {
        let asks = self.asks_of_lists();
        // What the function tells depends on it: one that writes a list has asked.
        if record::on() && !self.written_by(def).is_empty() {
            record::asked("asks_of_lists", || ().say(), || asks.say());
        }
        if !asks {
            return;
        }
        for &(t, how) in self.written_by(def).iter() {
            let t = self.subst(t, targs);
            self.note_list_write(t, how);
        }
    }

    /// A write through an `any` is lowered, of member `key` (`None`: an element, or a member known only
    /// at run time).
    pub(super) fn note_list_any_write(&mut self, key: Option<&str>) {
        let Some(hir::Def::Fn(f)) = self.cur_def.map(|d| self.hir.def(d)) else {
            return self.facts.list_any_write.set();
        };
        let of_views = VIEW_WRITES.iter().any(|m| f.name.starts_with(m));
        if !of_views && key.is_none_or(may_be_element) {
            self.facts.list_any_write.set();
        }
    }

    fn note_list_write(&mut self, t: TyId, how: How) {
        let t = self.canon(t);
        self.facts.list_writes.insert(t);
        if how & CUTS != 0 {
            self.facts.list_cuts.insert(t);
        }
    }

    fn written_by(&mut self, def: DefId) -> Rc<[(TyId, How)]> {
        if let Some(known) = self.list_writes_of.types.get(&def) {
            return known.clone();
        }
        let found = self.lists_in(def);
        let mut types = found.types.clone();
        for &(param, t, f, i) in &found.given {
            if param.is_none() {
                add(&mut types, t, self.writes_param(f, i));
            }
        }
        for (f, targs) in &found.values {
            let hir::Def::Fn(of) = self.hir.def(*f) else {
                continue;
            };
            for (i, p) in of.params.iter().enumerate() {
                let t = self.subst(of.body.locals[p.local.0 as usize].ty, targs);
                if matches!(self.kind(t), TyKind::Array(_)) {
                    add(&mut types, t, self.writes_param(*f, i));
                }
            }
        }
        let types: Rc<[(TyId, How)]> = types.into();
        self.list_writes_of.types.insert(def, types.clone());
        types
    }

    fn lists_in(&mut self, def: DefId) -> Rc<Found> {
        if let Some(known) = self.list_writes_of.found.get(&def) {
            return known.clone();
        }
        let found = Rc::new(lists_of(self.hir, def));
        self.list_writes_of.found.insert(def, found.clone());
        found
    }

    /// How function `f` writes the list its caller gives to param `index`, itself or by a function it
    /// gives it on to (0: not at all).
    fn writes_param(&mut self, f: DefId, index: usize) -> How {
        if let Some(&known) = self.list_writes_of.params.get(&(f, index)) {
            return known;
        }
        let mut seen = vec![(f, index)];
        let mut next = 0;
        let mut writes = 0;
        while let Some(&(f, i)) = seen.get(next) {
            next += 1;
            let name = match self.hir.def(f) {
                hir::Def::Fn(f) => &f.name,
                hir::Def::ExternFn(f) => &f.name,
                _ => "",
            };
            if name.starts_with(JSON_WRITERS) {
                continue;
            }
            // What a function outside the program does is not known.
            if !matches!(self.hir.def(f), hir::Def::Fn(_)) {
                writes = PUTS | CUTS;
                break;
            }
            let found = self.lists_in(f);
            if found.apart {
                continue;
            }
            writes |= found.params.get(&i).copied().unwrap_or(0);
            for &(param, _, g, k) in &found.given {
                if param == Some(i) && !seen.contains(&(g, k)) {
                    seen.push((g, k));
                }
            }
        }
        self.list_writes_of.params.insert((f, index), writes);
        writes
    }

    /// What every function that was lowered writes, and the code that is no function's: the
    /// initializers of module state and of fields.
    pub(super) fn close_lists(&mut self, next: &mut Boxing) {
        if !self.asks_of_lists() {
            return;
        }
        let hir = self.hir;
        let apart: Vec<DefId> = (0..hir.all_defs(record::between()).len() as u32)
            .map(DefId)
            .filter(|d| matches!(hir.def(*d), hir::Def::Global(_) | hir::Def::Adt(_)))
            .collect();
        for d in apart {
            for &(t, how) in self.written_by(d).iter() {
                self.note_list_write(t, how);
            }
        }
        // (Apart from the facts: this may be asked again.)
        let mut written = self.any_writes(next);
        // The mark of a frozen list is in its count word, where the mark of one that lasts would be.
        written.extend(self.facts.frozen_arrays.iter().copied());
        written.extend(self.facts.list_writes.iter().copied());
        let asked: Vec<TyId> = self.facts.writes_asked.iter().copied().collect();
        for t in asked {
            if !written.contains(&t) {
                next.unwritten.insert(t);
            } else if self.boxing.unwritten.contains(&t) {
                next.written_after.insert(t);
            }
        }
    }
}

impl Cx<'_> {
    /// What the program writes without its type: by an index or a name through an `any` that holds it, or
    /// through what stands for it.
    ///
    /// A view or a proxy writes what it stands for when a value of its own type is written. Where no element
    /// of the one can be one of the other (`x as string[]` of an `any` that holds objects) the write stops
    /// with a `TypeError` before it changes anything.
    fn any_writes(&mut self, next: &Boxing) -> FxHashSet<TyId> {
        let mut out = FxHashSet::default();
        let o = record::between();
        let written = |lists: &[TyId], cx: &Self| -> Vec<TyId> {
            let direct = |t: &&TyId| cx.facts.list_writes.contains(*t);
            lists.iter().filter(direct).copied().collect()
        };
        let views: Vec<TyId> = next.array_views.all(o).copied().collect();
        let views = written(&views, self);
        let records: Vec<TyId> = next.record_views.all(o).copied().collect();
        let tuples = (next.tuple_views.all(o)).any(|t| self.facts.tuple_writes.contains(t));
        let all = self.facts.list_any_write.get()
            || self.facts.any_delete.get()
            || !written(&records, self).is_empty()
            || tuples;
        // The names of the fields that are written of a type a proxy may stand for.
        let mut names: FxHashSet<String> = FxHashSet::default();
        let proxied: Vec<TyId> = next.proxy_types.all(o).copied().collect();
        for t in proxied {
            if !self.facts.list_writes.contains(&t) {
                continue;
            }
            if let TyKind::Adt(d, _) = *self.raw_kind(t) {
                if let hir::Def::Adt(a) = self.hir.def(d) {
                    names.extend(a.fields.iter().map(|f| f.name.clone()));
                }
            }
        }
        // (Those of an element are `list_any_write`'s: what is left of them here std's views write, to
        // lists. And `""` stands for a program that compares what an `any` holds.)
        let keys = self.facts.any_write_keys.iter();
        names.extend(keys.filter(|k| !may_be_element(k)).cloned());
        let held: Vec<TyId> = (self.facts.dyn_held.iter())
            .chain(&self.facts.proxied)
            .chain(&self.facts.proxy_targets)
            .copied()
            .collect();
        for t in held {
            let t = self.canon(t);
            let written = match self.kind(t) {
                TyKind::Array(_) => all || views.iter().any(|v| self.reaches(*v, t)),
                TyKind::Adt(d, _) => {
                    let named = match self.hir.def(d) {
                        // A name it has not is one more of its extra keys.
                        hir::Def::Adt(_) if self.keeps_extras(d) => !names.is_empty(),
                        hir::Def::Adt(a) => a.fields.iter().any(|f| names.contains(&f.name)),
                        _ => true,
                    };
                    all || named
                }
                _ => false,
            };
            if written {
                out.insert(t);
            }
        }
        out
    }

    /// May a write of a view of the list type `view` change a list of type `of`? Where elements are only put
    /// in, not if an element of neither can be one of the other.
    fn reaches(&mut self, view: TyId, of: TyId) -> bool {
        if !self.may_be_one(view, of, 0) {
            return false;
        }
        let (TyKind::Array(a), TyKind::Array(b)) = (self.kind(view), self.kind(of)) else {
            return true;
        };
        self.facts.list_cuts.contains(&view) || !(self.lacks(a, b) && self.lacks(b, a))
    }

    /// Has each object of type `a`, an object type, a field that none of type `b` has?
    fn lacks(&mut self, a: TyId, b: TyId) -> bool {
        let (TyKind::Adt(x, _), TyKind::Adt(y, _)) = (self.kind(a), self.kind(b)) else {
            return false;
        };
        let (hir::Def::Adt(of), hir::Def::Adt(no)) = (self.hir.def(x), self.hir.def(y)) else {
            return false;
        };
        let tys = self.fields_of(a).to_vec();
        of.fields.iter().zip(tys).any(|(f, t)| {
            let there = matches!(
                self.raw_kind(t),
                TyKind::Str | TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Array(_)
            );
            there && no.fields.iter().all(|g| g.name != f.name)
        })
    }

    /// May a value be both an `a` and a `b`, as a cast from an `any` tells them apart?
    fn may_be_one(&mut self, a: TyId, b: TyId, depth: u32) -> bool {
        /// What tells kinds of values apart.
        #[derive(PartialEq)]
        enum Is {
            Text,
            Number,
            Bool,
            List,
            Function,
            Object,
        }
        let is = |cx: &Self, t: TyId| match cx.raw_kind(t) {
            TyKind::Str => Some(Is::Text),
            TyKind::Int(_) | TyKind::Float(_) => Some(Is::Number),
            TyKind::Bool => Some(Is::Bool),
            TyKind::Array(_) | TyKind::Tuple(_) => Some(Is::List),
            TyKind::FnPtr { .. } | TyKind::Closure(_) => Some(Is::Function),
            TyKind::Adt(d, _) => match cx.hir.def(*d) {
                hir::Def::Adt(_) => Some(Is::Object),
                _ => None,
            },
            _ => None,
        };
        if let (TyKind::Array(x), TyKind::Array(y)) = (self.kind(a), self.kind(b)) {
            return depth > 4 || self.may_be_one(x, y, depth + 1);
        }
        let (Some(x), Some(y)) = (is(self, a), is(self, b)) else {
            return true;
        };
        if x != y {
            return false;
        }
        // An object of a class is no plain one, nor one of another family.
        match (self.class_root_of(a), self.class_root_of(b)) {
            (None, None) => true,
            (x, y) => x == y,
        }
    }
}

/// May a write of member `key` of an `any` be one of a list (`x.length = 0`, `x["1"] = v`), or is the key not
/// known?
fn may_be_element(key: &str) -> bool {
    key.is_empty() || key == "length" || key.starts_with(|c: char| c.is_ascii_digit())
}

/// Adds `how` to what `types` has of `t`.
fn add(types: &mut Vec<(TyId, How)>, t: TyId, how: How) {
    match types.iter_mut().find(|(known, _)| *known == t) {
        Some((_, all)) => *all |= how,
        None if how != 0 => types.push((t, how)),
        None => {}
    }
}
