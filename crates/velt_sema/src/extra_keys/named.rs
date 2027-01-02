//! The object types the program gives a key they lack through an `any` it makes of the object right
//! there (`(o as any).mark = true`, #5159): the write names the object and the key, so the objects of
//! the type keep the keys it lacks (`crate::extra_keys`), as Node's do. Functions with properties
//! (`crate::callables`) are such objects too. The key may be one known only when the program runs
//! (`o[k] = v`, #8399): it may be one the object lacks.
//!
//! A write through a value known only as an `any` names no type. It may reach an object without
//! fields that became an `any` (`let o: any = {}`, `fill({})`, a field `bag: any = {}`), which is
//! there to be given keys and has no field a key could be: such objects keep keys in a program
//! whose own live code writes through an `any` ([`empty_filled`]). The walk of live code tells both
//! ([`AddedKeys::own_write`], [`Ctx::note_held_any`]), of all it reaches, not the check of a body: a package that
//! was checked before the program (`crate::units`) is walked with it. An object made with fields, or
//! an instance of a class, that only such a write reaches stays a `TypeError`. A program without a
//! write pays nothing.
//!
//! An instance of a class gets a key by a write that names it, as an object does (#4511), and so do those of
//! the classes that extend its class, which it may be one of. The bodies ask of a class whether its
//! instances may have more keys (`Ctx::may_gain_field`): the round after the one that found it knows
//! ([`grown`]).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast;

use crate::any_iface_sites::instantiated_types;
use crate::body::lazy_std::Assumed;
use crate::callables::CALL_FIELD;
use crate::ctx::Ctx;
use crate::hir::{AdtKind, Callee, DefId, Expr, ExprKind as E, Intrinsic, LocalId, TyId, TyKind};
use crate::view_refusal::assumed::{grow, more_than};

/// What a check noted of the writes, in the program's own code, and of the casts that add a field.
#[derive(Clone, Default)]
pub(crate) struct AddedKeys {
    /// A cast between object types was taken for a view that adds a required field
    /// (`FnCx::adding_object_cast`): without a view in the program it is an error.
    pub hoped_view: bool,
    /// The casts whose value a member is assigned to (`(x as J).k = v`), with the type of the value
    /// cast once it is checked.
    casts: FxHashMap<Span, Option<TyId>>,
    /// The constants made of an object where they are declared, seen as `any` or as a record of its
    /// entries (`const o: any = { a: 1 }`, `const r = o as Record<string, number>`), with its type: a
    /// write through one names the object.
    made_of: FxHashMap<Constant, TyId>,
    /// The constants that such a constant is cast into, as an object type (`const x = o as T`).
    pub cast_from: Vec<CastFrom>,
    /// The program makes proxies: every such cast is a view of the object.
    pub proxies: bool,
    /// The program's own live code writes through an `any` ([`AddedKeys::own_write`]).
    own_writes: bool,
    /// The functions of std's `Reflect` the program's own live code names, and the live ones that
    /// write: one that is both writes for the program ([`AddedKeys::names_reflect`]).
    reflect: [FxHashSet<DefId>; 2],
    /// The types live code holds as an `any`, with the types of their fields and elements: each
    /// looked at once ([`Ctx::note_held_any`]).
    held: FxHashSet<TyId>,
    /// The object types without fields among them.
    empty: Vec<TyId>,
    /// The program lists the values of an object of a type without fields where nothing says what
    /// they are ([`AddedKeys::lists_any`]).
    lists_empty: bool,
    /// They are of any type: an earlier round found that such an object gets keys ([`grown`]).
    pub lists_any: bool,
    /// The types of the sources that `Object.assign` copies field by field.
    assigned: Vec<TyId>,
    /// Those whose objects may have keys their type lacks, by name: an earlier round found them ([`grown`]).
    pub assigns_given: Vec<String>,
}

/// The keys (empty: one known when the program runs) such writes give. A unit keeps those of its
/// packages (`crate::units`): the program's check answers with them which objects get one.
#[derive(Clone, Default)]
pub(crate) struct KeysGiven {
    /// The type of the object, one of an object type or an interface, and the key.
    known: FxHashSet<(TyId, String)>,
    /// Those of an object whose type has type parameters, and the definition written in.
    generic: FxHashSet<(DefId, TyId, String)>,
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    KeysGiven { known, generic }
}

/// `const x = o as T`, of a constant `o` that is seen as `any`.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct CastFrom {
    /// `x`, of type `to`.
    pub made: Constant,
    pub to: TyId,
    /// `o`, made of an object of type `from`.
    pub of: Constant,
    pub from: TyId,
}

/// A constant: a module's, or a local by where it is declared (its number is another in each closure that
/// captures it). A `let` is one here too: what it is declared with is what most writes through it reach,
/// and one that reaches another object is as if it weren't noted.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Constant {
    Global(DefId),
    Local(Span),
}

/// Where the local that a value is made of ([`local_of`]) is declared.
type Declared = Option<Span>;

/// The casts `(o as unknown as any)` is made of, the innermost last.
fn casts(e: &ast::Expr) -> Vec<Span> {
    let mut out = vec![];
    let mut e = e;
    loop {
        e = match &e.kind {
            ast::ExprKind::Paren(inner) => inner,
            ast::ExprKind::Cast { expr, .. } => {
                out.push(e.span);
                expr
            }
            _ => return out,
        };
    }
}

impl AddedKeys {
    /// `target` is assigned to: a member of a cast's value, which nothing else sees.
    pub(crate) fn expect(&mut self, target: &ast::Expr) {
        if let ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. } =
            &target.kind
        {
            (casts(object).into_iter()).for_each(|at| _ = self.casts.insert(at, None));
        }
    }

    /// Are the values that `Object.values` and `Object.entries` list of an object of a type without
    /// fields of any type? There are none, and the list fits every type, but in a program that gives
    /// such an object keys, which checks its bodies once more with that known.
    pub(crate) fn lists_any(&mut self) -> bool {
        self.lists_empty = true;
        self.lists_any
    }

    /// The walk of live code reached a function of the program's own that writes through an `any`.
    pub(crate) fn own_write(&mut self) {
        self.own_writes = true;
    }

    /// It reached one of the program's own that names function `d` of std's `Reflect`, which may
    /// write for it (`Reflect.set(o, k, v)`).
    pub(crate) fn names_reflect(&mut self, d: DefId) {
        self.reflect[0].insert(d);
        self.own_writes |= self.reflect[1].contains(&d);
    }

    /// It reached function `d` of std's `Reflect`, which writes through an `any`. std's proxies
    /// call some of them too, in a program that writes nothing.
    pub(crate) fn reflect_writes(&mut self, d: DefId) {
        self.reflect[1].insert(d);
        self.own_writes |= self.reflect[0].contains(&d);
    }

    /// Is a member of the value of the cast at `span` assigned to?
    pub(crate) fn expects(&self, span: Span) -> bool {
        self.casts.contains_key(&span)
    }

    /// The value of the cast at `span` is made of one of type `t`.
    pub(crate) fn made_of(&mut self, span: Span, t: TyId) {
        if let Some(of) = self.casts.get_mut(&span) {
            *of = Some(t);
        }
    }
}

/// What `seen`, a dynamic value or a record of one's entries, is made of on the spot: a value of another
/// type, or the innermost such value, a constant maybe.
fn source<'e>(cx: &Ctx, mut seen: &'e Expr) -> &'e Expr {
    while sees_objects(cx, seen.ty) {
        seen = match &seen.kind {
            E::ToDyn { expr, .. } | E::Upcast(expr) | E::Cast(expr) => expr,
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo | Intrinsic::Share),
                args,
            } if !args.is_empty() => &args[0],
            _ => return seen,
        };
    }
    seen
}

/// Is `t` a dynamic type or that of a record, a value of which may be any object?
fn sees_objects(cx: &Ctx, t: TyId) -> bool {
    cx.dynamic(t).is_some() || cx.view_record(t).is_some()
}

/// The `any` that `e` casts to an object type.
fn cast_of<'e>(cx: &Ctx, e: &'e Expr) -> Option<&'e Expr> {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } if !sees_objects(cx, e.ty) => args.first(),
        _ => None,
    }
}

/// The local that `e`, or the `any` it casts, is made of: where it is declared goes with `e` to the
/// functions below.
pub(crate) fn local_of(cx: &Ctx, e: &Expr) -> Option<LocalId> {
    let e = source(cx, cast_of(cx, e).unwrap_or(e));
    match e.kind {
        E::Local(l, _) if sees_objects(cx, e.ty) => Some(l),
        _ => None,
    }
}

/// The constant `e` names, a local declared `at`.
fn constant(e: &Expr, at: Declared) -> Option<Constant> {
    match e.kind {
        E::Local(..) => at.map(Constant::Local),
        E::Global(d) => Some(Constant::Global(d)),
        _ => None,
    }
}

/// The names of the properties of the object literal that `seen` is made of on the spot, or in the
/// declaration of a variable it names.
pub(crate) fn literal_keys(cx: &Ctx, seen: &Expr, at: Declared) -> Vec<String> {
    let adt = match converted(cx, seen, at).map(|t| cx.ty.kind(t)) {
        Some(TyKind::Adt(d, _)) => cx.adt(*d).filter(|a| a.kind != AdtKind::Class),
        _ => None,
    };
    (adt.into_iter())
        .flat_map(|a| a.fields.iter().map(|f| f.name.clone()))
        .collect()
}

/// The type of the object that `seen` is made of on the spot, or in the declaration of a constant it names.
fn converted(cx: &Ctx, seen: &Expr, at: Declared) -> Option<TyId> {
    let of = source(cx, seen);
    if !sees_objects(cx, of.ty) {
        return Some(of.ty);
    }
    cx.added_keys.made_of.get(&constant(of, at)?).copied()
}

/// What `init`, the value of the constant `made`, is a cast of, where that is a constant made of an object.
fn cast_from(cx: &Ctx, made: Constant, init: &Expr, at: Declared) -> Option<CastFrom> {
    let of = constant(source(cx, cast_of(cx, init)?), at)?;
    let from = *cx.added_keys.made_of.get(&of)?;
    Some(CastFrom {
        made,
        to: init.ty,
        of,
        from,
    })
}

/// The object types without fields, of the program's, whose objects live code holds as an `any`, by
/// themselves or in a field or an element of what it holds (`{ in: {} }`), in a program whose own
/// live code writes through one (module docs): sorted.
fn empty_filled(cx: &Ctx) -> Vec<TyId> {
    let writes = &cx.added_keys;
    if !writes.own_writes || writes.empty.is_empty() {
        return vec![];
    }
    let keeps = |t: &TyId| matches!(*cx.ty.kind(*t), TyKind::Adt(d, _) if super::keeps(cx, d));
    let mut out: Vec<TyId> = writes.empty.iter().copied().filter(keeps).collect();
    out.sort_unstable_by_key(|t| t.0);
    out
}

impl Ctx<'_> {
    /// The walk of live code found values of the types `held` put into an `any`: notes the object
    /// types without fields among them and among the types of the fields and the elements of the
    /// object types they are ([`empty_filled`]). Each type is looked at once in a check.
    pub(crate) fn note_held_any(&mut self, held: impl Iterator<Item = TyId>) {
        let mut todo: Vec<TyId> = held.filter(|t| self.added_keys.held.insert(*t)).collect();
        while let Some(t) = todo.pop() {
            let inner: Vec<TyId> = match *self.ty.kind(t) {
                TyKind::Adt(d, _) => {
                    // (A class's objects have the fields of their class.)
                    let object = |a: &crate::defs::AdtInfo| a.kind != AdtKind::Class;
                    if !self.adt(d).is_some_and(object) {
                        continue;
                    }
                    let fields = crate::any_iface_sites::key_sources::fields(self, d);
                    let fields: Vec<TyId> = fields.into_iter().map(|(_, f)| f).collect();
                    if fields.is_empty() {
                        self.added_keys.empty.push(t);
                    }
                    fields
                }
                TyKind::Array(e) | TyKind::Option(e, _) => vec![e],
                _ => continue,
            };
            todo.extend(
                inner
                    .into_iter()
                    .filter(|f| self.added_keys.held.insert(*f)),
            );
        }
    }

    /// May an object of type `source`, which `Object.assign` copies field by field, have keys its type lacks?
    /// A `no` holds for this round ([`grown`]).
    pub(crate) fn assigns_given(&mut self, source: TyId) -> bool {
        if !self.added_keys.assigned.contains(&source) {
            self.added_keys.assigned.push(source);
        }
        !self.added_keys.assigns_given.is_empty() && {
            let name = self.display(source);
            self.added_keys.assigns_given.contains(&name)
        }
    }

    /// Notes what object the constant `of`, declared with the value `init`, is made of, where it sees it as `any` or as a record.
    pub(crate) fn note_made_of(&mut self, of: Constant, init: &Expr, at: Declared) {
        let seen = self.dynamic(init.ty).is_some() || self.view_record(init.ty).is_some();
        if let Some(t) = converted(self, init, at).filter(|&t| seen && t != init.ty) {
            self.added_keys.made_of.insert(of, t);
        }
        if let Some(cast) = cast_from(self, of, init, at).filter(|_| !seen) {
            if !self.added_keys.cast_from.contains(&cast) {
                self.added_keys.cast_from.push(cast);
            }
        }
    }

    /// Notes the write of `key` (empty: one known when the program runs) to the record `obj` in the code of
    /// `body`, where it is one of an object's entries.
    pub(crate) fn note_record_write(
        &mut self,
        obj: &Expr,
        key: &str,
        (body, at): (Option<DefId>, Declared),
    ) {
        if let Some(t) = converted(self, obj, at).filter(|&t| t != obj.ty) {
            self.note_key_given(t, key, body);
        }
    }

    /// Notes the write of `key` to `object`, the `any` `obj`, in the code of `body`.
    pub(crate) fn note_named_write(
        &mut self,
        obj: &Expr,
        object: &ast::Expr,
        key: &str,
        (body, at): (Option<DefId>, Declared),
    ) {
        let cast = casts(object)
            .last()
            .and_then(|at| *self.added_keys.casts.get(at)?);
        if let Some(t) = converted(self, obj, at).or(cast) {
            self.note_key_given(t, key, body);
        }
    }

    /// An object of type `t` is given `key` in the code of `body`.
    fn note_key_given(&mut self, t: TyId, key: &str, body: Option<DefId>) {
        for t in parts(self, t) {
            if self.has_type_params(t) && !matches!(self.ty.kind(t), TyKind::Adt(..)) {
                if let Some(d) = body {
                    self.keys_given.generic.insert((d, t, key.to_string()));
                }
            } else if may_get(self, t, key) {
                self.keys_given.known.insert((t, key.to_string()));
            }
        }
    }
}

/// `t`, or the members of the union it is.
fn parts(cx: &mut Ctx, t: TyId) -> Vec<TyId> {
    let t = cx.ty.opt_payload(t).unwrap_or(t);
    let members = cx.union_members(t).unwrap_or_else(|| vec![t]);
    (members.into_iter())
        .map(|m| cx.ty.opt_payload(m).unwrap_or(m))
        .collect()
}

/// May an object held as a `t` be one that such a write gives `key`?
fn may_get(cx: &Ctx, t: TyId, key: &str) -> bool {
    match *cx.ty.kind(t) {
        TyKind::Dyn(..) => cx.dynamic(t).is_none(),
        TyKind::Adt(d, _) => lacks(cx, d, key),
        _ => false,
    }
}

/// Is `d` the type of functions with properties?
pub(super) fn callable(cx: &Ctx, d: DefId) -> bool {
    cx.adt(d).is_some_and(|a| {
        a.kind == AdtKind::Anon && a.fields.first().is_some_and(|f| f.name == CALL_FIELD)
    })
}

/// Is `d` an object type or a class whose objects can keep keys, without a field or a method `key`?
fn lacks(cx: &Ctx, d: DefId, key: &str) -> bool {
    let member = |a: &crate::defs::AdtInfo| {
        a.fields.iter().any(|f| f.name == key)
            || a.methods.contains_key(key)
            || a.methods.contains_key(&format!("set {key}"))
    };
    (super::may_get_keys(cx, d) || super::class_keeps(cx, d))
        && cx.adt(d).is_some_and(|a| !member(a))
}

/// May such a write give an object of the program's a key, as far as is known now?
pub(crate) fn any(cx: &Ctx) -> bool {
    let writes = &cx.keys_given;
    !writes.generic.is_empty()
        || !empty_filled(cx).is_empty()
        || (writes.known.iter()).any(|(t, key)| match *cx.ty.kind(*t) {
            TyKind::Dyn(iface, _) => implementers(cx, iface, key).next().is_some(),
            _ => true,
        })
}

/// Does such a write give a key to an object without fields whose values are listed ([`fills_empty`]), or
/// to one that an interface with methods, or an object literal
/// with some, is the type of, not known when the round started? What lists or tests the keys of
/// such a value asks the object only where that is known (`FnCx::may_gain_keys`).
pub(crate) fn grown(cx: &mut Ctx, assumed: &mut Assumed) -> bool {
    let asks = !assumed.view_extends
        && (cx.keys_given.known.iter()).any(|(t, key)| match *cx.ty.kind(*t) {
            TyKind::Dyn(iface, _) => implementers(cx, iface, key).next().is_some(),
            TyKind::Adt(d, _) => cx.literal_structs.contains(&d),
            _ => false,
        });
    assumed.view_extends |= asks;
    // The classes among them: who makes an instance, or asks for its keys, has to know.
    let given = objects(cx);
    let classes = more_than(&assumed.added_classes, super::added_classes(cx, &given));
    let gains = !classes.is_empty();
    grow(&mut assumed.added_classes, classes);
    assumed.view_extends |= gains;
    let lists = cx.added_keys.lists_empty && !assumed.lists_any && fills_empty(cx);
    assumed.lists_any |= lists;
    let assigned = more_than(&assumed.assigns_given, assigned_given(cx, given));
    let assigns = !assigned.is_empty();
    grow(&mut assumed.assigns_given, assigned);
    asks || gains || lists || assigns
}

/// The names of the types of `Object.assign`'s sources an object of which may be one of `given`, which a
/// write or a view gives a key.
fn assigned_given(cx: &mut Ctx, mut given: Vec<TyId>) -> Vec<String> {
    let sources = std::mem::take(&mut cx.added_keys.assigned);
    if sources.is_empty() {
        return vec![];
    }
    given.extend(cx.object_impls.views.extended.iter().copied());
    let mut out = vec![];
    for &s in &sources {
        let may = given.iter().any(|&g| {
            g == s
                || cx.one_type(g, s)
                || matches!((cx.ty.kind(g), cx.ty.kind(s)), (TyKind::Adt(g, _), TyKind::Adt(s, _))
                    if g == s || cx.class_extends(*g, *s))
        });
        if may {
            out.push(cx.display(s));
        }
    }
    cx.added_keys.assigned = sources;
    out.sort_unstable();
    out.dedup();
    out
}

/// Does the program give a key to an object of a type without fields?
fn fills_empty(cx: &Ctx) -> bool {
    let empty = |t: TyId| match *cx.ty.kind(t) {
        TyKind::Adt(d, _) => cx.adt(d).is_some_and(|a| a.fields.is_empty()),
        _ => false,
    };
    !empty_filled(cx).is_empty() || cx.keys_given.known.iter().any(|(t, _)| empty(*t))
}

/// Is a body noted here checked otherwise for what the program's objects get ([`grown`]), which a
/// package's can't know before there is a program?
pub(crate) fn asks_the_program(cx: &Ctx) -> bool {
    cx.added_keys.lists_empty
        || (cx.keys_given.known.iter()).any(|(t, _)| match *cx.ty.kind(*t) {
            TyKind::Dyn(..) => true,
            TyKind::Adt(d, _) => cx.literal_structs.contains(&d),
            _ => false,
        })
}

/// The object types implementing `iface`, or one extending it, that such a write of `key` reaches.
fn implementers<'c>(cx: &'c Ctx, iface: DefId, key: &'c str) -> impl Iterator<Item = TyId> + 'c {
    (cx.impls.iter())
        .filter(move |m| cx.extends_or_is_iface(m.iface, iface, 0))
        .map(|m| m.ty)
        .filter(move |&t| matches!(*cx.ty.kind(t), TyKind::Adt(d, _) if lacks(cx, d, key)))
}

/// The types of the objects such writes may give a key, once every body is checked.
pub(super) fn objects(cx: &mut Ctx) -> Vec<TyId> {
    let mut writes: Vec<(TyId, String)> = cx.keys_given.known.iter().cloned().collect();
    let generic: Vec<_> = cx.keys_given.generic.iter().cloned().collect();
    let sites = generic.iter().map(|(d, t, _)| (*d, *t)).collect();
    for (i, t) in instantiated_types(cx, sites) {
        for t in parts(cx, t) {
            if may_get(cx, t, &generic[i].2) {
                writes.push((t, generic[i].2.clone()));
            }
        }
    }
    let mut out: Vec<TyId> = vec![];
    out.extend(empty_filled(cx));
    for (t, key) in writes {
        match *cx.ty.kind(t) {
            TyKind::Dyn(iface, _) => out.extend(implementers(cx, iface, &key)),
            _ => out.push(t),
        }
    }
    out.sort_unstable_by_key(|t| t.0);
    out.dedup();
    out
}
