//! What a call does to a part of a value it is given, for the check of spawned calls ([`super`]):
//! `c.label()` after a task changed `n` of `c` loses nothing when `label` reads other fields, nor
//! does `c.reset()`, which writes `n` first.

use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic as I, LocalId, PassMode, TyId, TyKind,
};

use super::super::changes::in_library;
use super::flow::{meet, At, Flow, Part};
use super::keys::Key;
use super::Whose;

/// The part of an array, a `Map` or a `Set` its elements are, as a field.
pub(super) const ELEMENT: &str = "[]";
/// An element found by a name, a copy or a method, by the number `index`, if one is written there (`[?1]`):
/// from the end (`[?-1]`), or one from that number on (`[?1+]`).
pub(super) fn any_element(index: Option<String>) -> String {
    format!("[?{}]", index.unwrap_or_default())
}

/// Before the fields of a change that is [`Part::added`] or [`Part::each`]. (Sorted behind the others.)
const ADDED: &str = "~";

/// Are `fields`, of what [`Touched::certain`] gives, those of such a change?
pub(super) fn is_added(fields: &[String]) -> bool {
    fields.first().is_some_and(|f| f == ADDED)
}

/// `fields` of such a change, as [`Touched::certain`] gives them.
pub(super) fn as_added(mut fields: Vec<String>) -> Vec<String> {
    fields.insert(0, ADDED.to_string());
    fields
}

/// Is `f` an element of an array, as a field?
pub(super) fn is_element(f: &str) -> bool {
    f.starts_with('[')
}

/// Is `f` an element found as [`any_element`] says?
pub(super) fn is_any(f: &str) -> bool {
    f.starts_with("[?")
}

/// Is `f` an element whose number isn't known?
pub(super) fn is_unnumbered(f: &str) -> bool {
    f == ELEMENT || f == "[?]" || f.ends_with("+]")
}

/// How many there are.
pub(super) const LENGTH: &str = "length";

/// A function's parameter, or a closure's capture, a value goes into.
pub(super) type Into = (DefId, LocalId);

/// Whether a function reads, and whether it writes, a part of a value given to it.
#[derive(Clone, Copy, PartialEq, Default)]
pub(super) struct Touch {
    pub reads: bool,
    pub writes: bool,
}

/// What a call does with argument `i`.
pub(super) enum Given {
    /// Reads it, or a part of it.
    Read(Option<&'static str>),
    /// Goes on with it as a function's parameter.
    Into(Into),
    /// Gives its elements to a closure ([`element_params`]).
    Elements,
    /// Looks at which object it is, or keeps it: not at what is in it.
    Kept,
    /// Not known.
    Unknown,
}

/// A change a task makes to a value: the fields from the value on, as far as they are known, and
/// the type at each step, the value's own first.
pub(super) struct Changed {
    pub fields: Vec<String>,
    pub types: Vec<TyId>,
}

impl Changed {
    /// The type of a value of type `ty` and of each of `fields` on, as far as they are told without
    /// type arguments.
    pub fn types_of(cx: &Ctx, ty: TyId, fields: &[String]) -> Vec<TyId> {
        let mut types = vec![ty];
        for f in fields {
            let mut at = types[types.len() - 1];
            while let TyKind::Option(t, _) = cx.ty.kind(at) {
                at = *t;
            }
            let next = match (f.as_str(), cx.ty.kind(at)) {
                (f, _) if is_element(f) => element(cx, at),
                (_, TyKind::Adt(d, _)) => (cx.adt(*d))
                    .and_then(|a| a.fields.iter().find(|x| x.name == *f))
                    .map(|x| x.ty),
                _ => None,
            };
            let Some(t) = next else { break };
            types.push(t);
        }
        types
    }

    /// `fields` of a value of type `ty`.
    pub fn new(cx: &mut Ctx, ty: TyId, fields: Vec<String>) -> Changed {
        let mut types = vec![ty];
        let mut at = ty;
        for f in &fields {
            while let TyKind::Option(t, _) = cx.ty.kind(at) {
                at = *t;
            }
            let next = match (f.as_str(), cx.ty.kind(at).clone()) {
                (f, _) if is_element(f) => element(cx, at),
                (_, TyKind::Tuple(ts)) => f.parse().ok().and_then(|i: usize| ts.get(i).copied()),
                (_, TyKind::Adt(d, args)) => {
                    let of = cx
                        .adt(d)
                        .and_then(|a| a.fields.iter().find(|x| x.name == *f));
                    of.map(|x| x.ty).map(|t| cx.subst(t, &args))
                }
                _ => None,
            };
            let Some(t) = next else { break };
            types.push(t);
            at = t;
        }
        Changed { fields, types }
    }

    /// The fields as they are written, with the numbers of elements, which are as any others now.
    pub fn written(&mut self) -> Vec<String> {
        let written = self.fields.clone();
        for f in self.fields.iter_mut().filter(|f| is_any(f)) {
            *f = ELEMENT.to_string();
        }
        written
    }

    /// The change of a value of type `ty` that `self`, of a value of type `of` it is, holds or is
    /// held by, makes; `None` where that isn't told by the types.
    pub fn of(mut self, cx: &Ctx, ty: TyId) -> Option<Changed> {
        if let Some(i) = self.types.iter().position(|t| *t == ty) {
            self.types.drain(..i);
            self.fields.drain(..i);
            return Some(self);
        }
        if element(cx, ty) != self.types.first().copied() {
            return None;
        }
        self.types.insert(0, ty);
        self.fields.insert(0, ELEMENT.to_string());
        Some(self)
    }

    /// The fields from a value of type `ty` on, where one is on the way.
    pub fn from(&self, ty: TyId) -> Option<&[String]> {
        let at = self.types.iter().position(|t| *t == ty)?;
        self.fields.get(at..)
    }
}

/// The type of the elements of an array, a `Map` or a `Set`.
pub(super) fn element(cx: &Ctx, ty: TyId) -> Option<TyId> {
    if !container(cx, ty) {
        return None;
    }
    match cx.ty.kind(ty) {
        TyKind::Array(e) => Some(*e),
        TyKind::Adt(_, args) => args.last().copied(),
        _ => None,
    }
}

/// The parameters that get an element of the container `args[0]` of the closures among a method's
/// arguments (`jobs.map((j) => j.out)`); `None` when it is given no closure.
pub(super) fn element_params(cx: &Ctx, args: &[Expr]) -> Option<Vec<Into>> {
    let of = element(cx, args.first()?.ty)?;
    let mut out = None;
    for a in &args[1..] {
        let E::Closure(k) = super::unshared(a).kind else {
            continue;
        };
        let list = out.get_or_insert_with(Vec::new);
        if let Some(Def::Fn(f)) = &cx.defs[k.0 as usize] {
            let own = f.params.iter().skip(f.captures.len());
            let gets = own.filter(|p| f.body.locals[p.local.0 as usize].ty == of);
            list.extend(gets.map(|p| (k, p.local)));
        }
    }
    out
}

/// The answers so far.
#[derive(Default)]
pub(super) struct Touched {
    flows: FxHashMap<DefId, Option<Rc<Flow>>>,
    asked: FxHashMap<(Into, Vec<String>), Touch>,
    changes: FxHashMap<Into, Vec<Part>>,
    entries: FxHashMap<(Into, Vec<String>, Key), bool>,
    /// The values asked about in [`calls`](Self::calls), one in another.
    calling: Vec<Into>,
    /// The changes that are only warned about count too ([`Part::each`], [`Part::added`]).
    pub warned: bool,
    /// Some such change was left out.
    pub left: bool,
}

impl Touched {
    pub fn with(warned: bool) -> Touched {
        Touched {
            warned,
            ..Touched::default()
        }
    }

    pub fn flow(&mut self, cx: &Ctx, d: DefId) -> Option<Rc<Flow>> {
        if let Some(f) = self.flows.get(&d) {
            return f.clone();
        }
        // None of the body asked about, which is taken out meanwhile: not kept.
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            return None;
        };
        let f = Some(Rc::new(Flow::new(cx, &f.body.block)));
        self.flows.insert(d, f.clone());
        f
    }

    /// The parts of the value it is given that `into` is certain to change, itself or by a method it
    /// calls on it. Not one it may set back: changed more than once, and not only added to. Those that
    /// are [`Part::added`] or [`Part::each`] begin with [`ADDED`].
    pub fn certain(&mut self, cx: &Ctx, into: Into) -> Vec<Vec<String>> {
        let mut out: Vec<_> = (self.certain_or_same(cx, into).into_iter())
            .map(|(fields, _)| fields)
            .collect();
        out.dedup();
        out
    }

    /// [`certain`](Self::certain), each with whether it may set the part to what it is.
    pub fn certain_or_same(&mut self, cx: &Ctx, into: Into) -> Vec<(Vec<String>, bool)> {
        let all = self.changes(cx, into);
        let back = |p: &Part| {
            // One that is found by a name or a copy puts no other back.
            let counts = |x: &&Part| p.added || !x.added;
            let same = || (all.iter().filter(counts)).filter(|x| meet(&x.fields, &p.fields));
            same().count() > 1 && same().any(|x| !x.adds)
        };
        let sure: Vec<&Part> = all.iter().filter(|p| p.sure && !back(p)).collect();
        let warned = |p: &Part| p.each || p.added;
        self.left |= !self.warned && sure.iter().any(|p| warned(p));
        let sure = sure.into_iter().filter(|p| self.warned || !warned(p));
        let fields = |p: &Part| match warned(p) {
            true => as_added(p.fields.clone()),
            false => p.fields.clone(),
        };
        let mut out: Vec<_> = sure.map(|p| (fields(p), p.same)).collect();
        out.sort();
        out.dedup();
        out
    }

    fn changes(&mut self, cx: &Ctx, into: Into) -> Vec<Part> {
        if let Some(c) = self.changes.get(&into) {
            return c.clone();
        }
        // Of a call of itself: nothing more.
        self.changes.insert(into, vec![]);
        let flow = self.flow(cx, into.0);
        let c = flow.map(|f| f.changes(into.1, &mut |i| self.changes(cx, i)));
        let c = c.unwrap_or_default();
        self.changes.insert(into, c.clone());
        c
    }

    /// Is `into` certain to read what the `Map` or `Set` at `path` of the value it is given has: all of it,
    /// or the entry `of`, a key as it has it?
    pub fn reads_entries(&mut self, cx: &Ctx, into: Into, path: &[String], of: &Key) -> bool {
        let key = (into, path.to_vec(), of.clone());
        if let Some(r) = self.entries.get(&key) {
            return *r;
        }
        // Of a call of itself: nothing more.
        self.entries.insert(key.clone(), false);
        let v = Whose::Local(into.1);
        let r = self.flow(cx, into.0).is_some_and(|f| {
            f.reads_entries(v, (path, of), false, &mut |i, rest| {
                self.reads_entries(cx, i, rest, &of.within(cx, i.0, &f))
            })
        });
        self.entries.insert(key, r);
        r
    }

    /// Is `into`, a value of type `ty` that has a function at `place`, certain to have that called (`late`: once
    /// the body has waited)?
    pub fn calls(&mut self, cx: &Ctx, (into, ty): (Into, TyId), place: &At, late: bool) -> bool {
        // (Of a call of itself: nothing more.)
        if self.calling.contains(&into) || self.calling.len() > 4 {
            return false;
        }
        let Some(flow) = self.flow(cx, into.0) else {
            return false;
        };
        self.calling.push(into);
        // Taken out of a list, a `Map` or an `any`, it is what is taken that is called.
        let any = cx.dynamic(ty) == Some(crate::any::Dynamic::Any);
        let whole = any || container(cx, ty);
        let r = flow.calls_in((into.1, place), (late, whole, any), &mut |i, rest| {
            let Some(Def::Fn(f)) = &cx.defs[i.0 .0 as usize] else {
                return false;
            };
            let ty = f.body.locals[i.1 .0 as usize].ty;
            self.calls(cx, (i, ty), rest, false)
        });
        self.calling.pop();
        r
    }

    /// May what `d` changes change after the call returned?
    pub fn late(&mut self, cx: &Ctx, d: DefId) -> bool {
        self.flow(cx, d).is_none_or(|f| f.late)
    }

    /// What `into` does with `fields` of the value it is given.
    pub fn of(&mut self, cx: &Ctx, into: Into, fields: &[String]) -> Touch {
        let key = (into, fields.to_vec());
        if let Some(t) = self.asked.get(&key) {
            return *t;
        }
        // Of a call of itself: nothing more.
        self.asked.insert(key.clone(), Touch::default());
        let (d, local) = into;
        let t = match self.flow(cx, d) {
            Some(f) => f.touches(local, fields, &mut |i, rest| self.of(cx, i, rest)),
            // The body asked about.
            None => Touch {
                reads: true,
                writes: false,
            },
        };
        self.asked.insert(key, t);
        t
    }
}

/// May a value of type `ty` be an object, or hold one?
pub(super) fn object(cx: &Ctx, ty: TyId) -> bool {
    match cx.ty.kind(ty) {
        TyKind::Option(t, _) => object(cx, *t),
        TyKind::Adt(..) | TyKind::Array(_) | TyKind::Dyn(..) | TyKind::Tuple(_) => true,
        TyKind::Param(_) => true,
        _ => false,
    }
}

/// Is `d` a method?
pub(super) fn is_method(cx: &Ctx, d: DefId) -> bool {
    matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if f.self_ty.is_some())
}

/// Does `callee`, of the library, change what it is called on (`xs.push(1)`, `d.setTime(0)`)? Not a
/// `RegExp`'s methods, which keep where they were. `true`: it only adds to it.
pub(super) fn changes_it(cx: &Ctx, callee: &Callee) -> Option<bool> {
    match callee {
        Callee::Intrinsic(I::ArrayPush) => Some(true),
        Callee::Intrinsic(I::ArrayPop | I::ArrayRemove | I::ArrayTruncate) => Some(false),
        Callee::Def(d, _) if in_library(cx, *d) => match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) if f.self_ty.is_some() => {
                let changes = (f.params.first()).is_some_and(|p| p.mode == PassMode::BorrowMut);
                let adds = ["push", "unshift", "add"]
                    .iter()
                    .any(|m| f.name.strip_suffix(m).is_some_and(|n| n.ends_with('.')));
                (changes && !f.name.contains("RegExp")).then_some(adds)
            }
            _ => None,
        },
        _ => None,
    }
}

/// Does the call `callee(args)` of the library change how many elements its array has
/// (`xs.push(1)`)? Not one that only changes their order or puts others in their place, nor
/// `splice`, which may.
pub(super) fn changes_length(cx: &Ctx, callee: &Callee, args: &[Expr]) -> bool {
    let array = (args.first()).is_some_and(|a| matches!(cx.ty.kind(a.ty), TyKind::Array(_)));
    match callee {
        Callee::Intrinsic(I::ArrayPush) => array && args.len() > 1,
        Callee::Intrinsic(I::ArrayPop) => array,
        Callee::Def(d, _) if in_library(cx, *d) => match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => match f.name.rsplit('.').next() {
                Some("push" | "unshift") => array && args.len() > 1,
                Some("pop" | "shift") => array,
                _ => false,
            },
            _ => false,
        },
        _ => false,
    }
}

/// Is `ty` an array, or a library's `Map` or `Set`?
pub(super) fn container(cx: &Ctx, ty: TyId) -> bool {
    match cx.ty.kind(ty) {
        TyKind::Array(_) => true,
        TyKind::Adt(d, _) => cx.adt(*d).is_some_and(|a| {
            cx.scopes[a.module].is_library && matches!(a.name.as_str(), "Map" | "Set")
        }),
        _ => false,
    }
}

/// What the call `callee(args)` does with argument `i`.
pub(super) fn given(cx: &Ctx, callee: &Callee, args: &[Expr], i: usize) -> Given {
    match callee {
        Callee::Def(d, _) if !in_library(cx, *d) => match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => match f.params.get(i) {
                Some(p) => Given::Into((*d, p.local)),
                None => Given::Unknown,
            },
            // The body asked about, which calls itself.
            _ => Given::Read(None),
        },
        Callee::Def(d, _) => {
            let method = match &cx.defs[d.0 as usize] {
                Some(Def::Fn(f)) if f.self_ty.is_some() => f.name.rsplit('.').next(),
                _ => None,
            };
            let holds = args.first().is_some_and(|a| container(cx, a.ty));
            match (method, i) {
                (Some(_), 0) if holds && element_params(cx, args).is_some() => Given::Elements,
                (Some(m), 0) if holds => on_container(m),
                (Some(_), 1..) if holds => Given::Kept,
                _ => Given::Read(None),
            }
        }
        Callee::Intrinsic(x) => match x {
            I::ArrayLen | I::SpreadLen => Given::Read(Some(LENGTH)),
            I::Same
            | I::SameValue
            | I::IsNull
            | I::IsNullish
            | I::HoldsNull
            | I::IsExactClass
            | I::Truthy
            | I::Hash
            | I::KeyEq
            | I::KeyOf
            | I::Freeze
            | I::IsFrozen
            | I::ArrayPush => Given::Kept,
            I::IncludesEq if i > 0 => Given::Kept,
            _ => Given::Read(None),
        },
        // Through an interface that one method implements (an object literal's own method is called
        // so): that method's parameter.
        Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
            match crate::ownership::patch::sole_method(cx, callee, args) {
                Some(m) => given(cx, &Callee::Def(m, vec![]), args, i),
                None => Given::Unknown,
            }
        }
        Callee::Indirect(_) => match super::own_method::given(cx, callee, args, i) {
            Some(into) => Given::Into(into),
            None => Given::Unknown,
        },
        Callee::Virtual { .. } => Given::Unknown,
    }
}

/// What method `m` of an array, a `Map` or a `Set` does with it.
fn on_container(m: &str) -> Given {
    match m.trim_start_matches('<').trim_end_matches('>') {
        "push" | "unshift" | "set" | "add" | "clear" | "delete" | "fill" => Given::Kept,
        "length" | "size" | "has" | "keys" | "isEmpty" => Given::Read(Some(LENGTH)),
        _ => Given::Read(None),
    }
}
