//! What each definition says to the walks that ask which closures change what they captured
//! ([`super`]), as facts (`crate::facts`), for a reload: where an edit makes no fact new and leaves
//! none out, all these walks know of the whole program is as in the kept check ([`super::again`]).
//!
//! The facts are those the scans of the whole program gather, by the same code over one definition:
//! function values and what literals store ([`Literals`]), the fields given what isn't new ([`super::super::fed`]),
//! the stores by key ([`super::super::keyed`]), and what is converted to dynamic values and back
//! ([`super::super::named`]). They are told by the numbers of definitions and types, good within a kept check.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::facts::{About, Counted, Fact};
use crate::hir::{Def, DefId, TyId, TyKind};
use crate::ownership::local_closures::walk;
use crate::ownership::reach::outer;

use super::super::changes::Memo;
use super::super::converts::{gets_dynamic, in_library_module, Converts};
use super::super::fed::feeds;
use super::super::gives::{code_of, fields_of};
use super::super::holds::captured;
use super::super::keyed::{Keyed, Storing};
use super::super::named::{texts, Types};
use super::super::targets::Literals;
use super::super::types::mentions_param;

/// What the definitions of a kept check say.
pub(super) struct Said {
    /// Those of the program and its packages, each with what it says, in order and once.
    by: FxHashMap<DefId, Box<[Fact]>>,
    /// The functions in each that is in no other, by it.
    within: FxHashMap<DefId, Vec<DefId>>,
    /// How many say each fact, std's code of the program too.
    counted: Counted,
    storing: Storing,
    /// The definitions of std that the program has.
    std: Vec<usize>,
}

/// The walk over one definition after another.
struct Say<'a> {
    lits: &'a Literals,
    storing: &'a Storing,
    texts: Vec<DefId>,
    memo: Memo,
}

impl Said {
    pub(super) fn of(cx: &mut Ctx, lits: &Literals, keyed: Keyed) -> Said {
        let storing = Storing::of(cx, lits, keyed);
        let mut say = Say::new(cx, lits, &storing);
        let mut by: FxHashMap<DefId, Box<[Fact]>> = FxHashMap::default();
        let mut within: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
        let mut counted = Counted::default();
        let (std, own) = definitions(cx);
        for &i in &std {
            counted.add(&say.def(cx, DefId(i as u32)));
        }
        for d in own {
            let facts = say.def(cx, d);
            counted.add(&facts);
            within.entry(outer(cx, d)).or_default().push(d);
            by.insert(d, facts);
        }
        Said {
            by,
            within,
            counted,
            storing,
            std,
        }
    }

    /// Where the functions in `reach`, each with those in it, may say something else: those there are of them
    /// now, and those there were. `Err`: what the program says for the first time or no longer. A definition
    /// that reaches none of what is other says what it said: what is asked beside its own code is whether a
    /// function below it gives new values.
    pub(super) fn news(
        &self,
        cx: &mut Ctx,
        lits: &Literals,
        reach: &FxHashSet<DefId>,
    ) -> Result<(Vec<DefId>, FxHashSet<DefId>), &'static str> {
        let (std, own) = definitions(cx);
        if std != self.std {
            return Err("the code of std the program has");
        }
        // (A type's own values for its fields are no part of what is reached.)
        let asked = |cx: &Ctx, d: DefId| match &cx.info[d.0 as usize] {
            DefInfo::Adt(_) => true,
            _ => reach.contains(&outer(cx, d)),
        };
        let now: Vec<DefId> = own.into_iter().filter(|&d| asked(cx, d)).collect();
        let mut say = Say::new(cx, lits, &self.storing);
        let says: FxHashMap<DefId, Box<[Fact]>> =
            (now.iter()).map(|&d| (d, say.def(cx, d))).collect();
        let were = reach.iter().filter_map(|d| self.within.get(d)).flatten();
        let were: FxHashSet<DefId> = were.copied().collect();
        let all: FxHashSet<DefId> = says.keys().chain(&were).copied().collect();
        fn of(by: &FxHashMap<DefId, Box<[Fact]>>, d: DefId) -> &[Fact] {
            by.get(&d).map_or(&[], |f| f)
        }
        let edited = all.iter().map(|&d| (of(&self.by, d), of(&says, d)));
        match self.counted.news(edited, |_| true) {
            Some(about) => Err(about.words()),
            None => Ok((now, were)),
        }
    }

    /// How many definitions say how many facts, and how many of these there are.
    pub(super) fn size(&self) -> (usize, usize, usize) {
        let facts = self.by.values().map(|f| f.len()).sum();
        (self.by.len(), facts, self.counted.len())
    }
}

/// The definitions whose code the scans read: std's, and the program's with its packages'.
fn definitions(cx: &Ctx) -> (Vec<usize>, Vec<DefId>) {
    let mut all = crate::body::lazy_std::walked(cx, cx.defs.len());
    all.extend(crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT));
    all.sort_unstable();
    all.dedup();
    let (own, std): (Vec<usize>, Vec<usize>) =
        (all.into_iter()).partition(|&i| i as u32 >= cx.unit_base);
    (std, own.into_iter().map(|i| DefId(i as u32)).collect())
}

fn fact(about: About, what: impl Hash) -> Fact {
    let mut s = DefaultHasher::new();
    what.hash(&mut s);
    about.fact(s.finish())
}

/// What `d` throws, and the causes it gives ([`super::super::rejected`]).
fn thrown(cx: &Ctx, d: DefId, out: &mut Vec<Fact>) {
    if let Some((types, keeps)) = crate::values_thrown::thrown_by(cx, d) {
        for (n, types) in types.iter().enumerate() {
            match types {
                None => out.push(fact(About::Thrown, (n, None::<TyId>))),
                Some(ts) => out.extend(ts.iter().map(|t| fact(About::Thrown, (n, Some(t))))),
            }
        }
        if keeps {
            out.push(fact(About::Thrown, 2usize));
        }
        let causes = crate::names_cause::causes_of(cx, d).unwrap_or_default();
        if causes != Default::default() {
            out.push(fact(About::Thrown, (3usize, causes)));
        }
    }
}

impl<'a> Say<'a> {
    fn new(cx: &Ctx, lits: &'a Literals, storing: &'a Storing) -> Say<'a> {
        Say {
            lits,
            storing,
            texts: texts(cx),
            memo: Memo::default(),
        }
    }

    /// What `d` says.
    fn def(&mut self, cx: &mut Ctx, d: DefId) -> Box<[Fact]> {
        velt_common::give_up::point();
        let mut out = vec![];
        self.values(cx, d, &mut out);
        self.fed(cx, d, &mut out);
        self.named(cx, d, &mut out);
        thrown(cx, d, &mut out);
        out.sort_unstable();
        out.dedup();
        out.into()
    }

    /// The function values it makes, what its literals store, and its stores by key.
    fn values(&self, cx: &mut Ctx, d: DefId, out: &mut Vec<Fact>) {
        let mut own = Literals::default();
        own.scan_def(cx, d);
        own.scan_fields(cx, d);
        for &(g, ty) in own.made() {
            let Some(Def::Fn(f)) = &cx.defs[g.0 as usize] else {
                continue;
            };
            out.push(fact(About::Made, (g, ty)));
            // By its type a call finds what it captured. (One of a type of its own fits every call.)
            let ty = matches!(cx.ty.kind(ty), TyKind::FnPtr { .. }).then_some(ty);
            out.extend(captured(f).map(|t| fact(About::Captured, (ty, t))));
        }
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            let params: Vec<TyId> = f.params[f.captures.len()..].iter().map(|p| p.ty).collect();
            out.push(fact(About::Typed, (d, params)));
        }
        for (at, fns) in own.fields.iter().chain(&own.methods) {
            match fns {
                Some(fns) => out.extend(fns.iter().map(|g| fact(About::Stored, (at, Some(g))))),
                None => out.push(fact(About::Stored, (at, None::<DefId>))),
            }
        }
        out.extend(own.spread.iter().map(|d| fact(About::Converted, (0u8, d))));
        out.extend(
            own.from_any
                .iter()
                .map(|d| fact(About::Converted, (1u8, d))),
        );
        out.extend(own.to_any.iter().map(|t| fact(About::Converted, (2u8, t))));
        let by_key = self.storing.said(cx, (d, &own), self.lits);
        out.extend(by_key.into_iter().map(|n| About::Keyed.fact(n)));
    }

    /// The fields it gives what isn't new.
    fn fed(&mut self, cx: &mut Ctx, d: DefId, out: &mut Vec<Fact>) {
        let mut fed = FxHashSet::default();
        if !feeds(cx, d, &mut self.memo, &mut fed) {
            out.push(fact(About::Fed, None::<DefId>));
        }
        out.extend(fed.iter().map(|f| fact(About::Fed, Some(f))));
    }

    /// What it converts to dynamic values and back, with what says of which types that is
    /// ([`super::super::named::named`]).
    fn named(&self, cx: &Ctx, d: DefId, out: &mut Vec<Fact>) {
        let module = match &cx.info[d.0 as usize] {
            DefInfo::Fn(f) => Some(f.module),
            DefInfo::Global(g) => Some(g.module),
            DefInfo::Adt(a) => Some(a.module),
            _ => None,
        };
        let std = module.is_some_and(|m| cx.scopes[m].is_std);
        let app = module.is_some_and(|m| !in_library_module(cx, m));
        // Whose code it is, `n`: which question.
        let mut say = |n: u8, d: Option<DefId>, to: Option<DefId>, types: &[TyId]| {
            out.push(fact(About::Converted, (std, app, n, d, to, types)));
        };
        let mut types = Types::new(cx, &self.texts);
        types.std = std;
        match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => walk::block(&f.body.block, &mut types),
            Some(Def::Global(g)) => walk::expr(&g.init, &mut types),
            _ => {}
        }
        let open = |t: &TyId| mentions_param(cx, *t);
        // The types of generic classes: of a type parameter of theirs a method converts.
        for &t in types.all() {
            let alone = crate::types::contents(cx.ty.kind(t)).is_empty();
            if !alone && !(std && open(&t)) {
                say(3, None, None, &[t]);
            }
        }
        for t in &types.extracted {
            match (open(t), std) {
                (true, _) => say(4, Some(d), None, &[*t]),
                (false, false) => say(4, None, None, &[*t]),
                (false, true) => {}
            }
        }
        if types.converted.types.iter().any(open) {
            say(5, Some(d), None, &[]);
        }
        for (to, args) in &types.calls {
            let within = args.iter().any(open).then_some(d);
            if !std || within.is_some() {
                say(6, within, Some(*to), args);
            }
        }
        for &t in &types.any_args {
            say(8, None, None, &[t]);
        }
        if std {
            return;
        }
        let mut converts = Converts::new(&self.texts);
        code_of(cx, d, &|_| true, &mut converts);
        fields_of(cx, d, &|_| true, &mut converts);
        for &t in &converts.types {
            say(9, None, None, &[t]);
        }
        let from_package = app
            && gets_dynamic(cx, &mut |found| {
                code_of(cx, d, &|_| true, found);
                fields_of(cx, d, &|_| true, found);
            });
        if from_package {
            say(10, None, None, &[]);
        }
    }
}
