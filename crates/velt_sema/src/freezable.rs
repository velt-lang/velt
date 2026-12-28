//! Values frozen at run time (#2623): `Object.freeze(x)` of a value made before, whose type the
//! program writes, or whose values reach `Object.isFrozen`. Node throws a `TypeError` on a write
//! to a frozen object's field, so such a type keeps a mark on each object (`RC_FROZEN` in its
//! count word, rt_abi.md "Counted objects"): `Intrinsic::Freeze` sets it, `Intrinsic::IsFrozen`
//! reads it, and every field write of the type tests it first and calls std's
//! `frozenWriteError`, whose `TypeError` is a runtime fault outside the typed throw sets: a
//! `catch` of the same function catches it, and it ends the program anywhere else
//! (`body::expr::catch_any`, owner decision q105).
//!
//! Which types need the mark is known once every body is checked (`object_copies::check`
//! gathers the writes and the `Object.freeze` sites), so a program that finds such types is
//! checked again with them known, as for the other facts a round learns too late
//! (`crate::rounds`): their keys ride in `lazy_std::Assumed::frozen`, and in that round
//! [`Ctx::frozen_checked`] makes each write of one tested and `Object.freeze` sets the mark. The
//! set is closed over the types sharing a value's storage (`object_copies::related`), so a
//! write through a view type is tested too (`hir::Program::freezable`).
//!
//! A write through `any`, or through a record that may be a view of an object an `any` holds,
//! reaches such a type's objects through its write glue, which tests the mark too (step 2 of
//! #2623, `velt_vir` `any_set.rs`): the field is not written, and the write site throws the same
//! `TypeError`.
//!
//! Arrays (#3513) are keyed by their element type (`frozen_array.rs`); lowering finds their types.
//!
//! A type is freezable when it is an object type without type parameters (not a class, nor a
//! generic object type: those keep the "not supported yet" error), or the hidden type of an
//! object literal with methods without type parameters (`Ctx::marked_literal`) frozen as its
//! interface value, whose objects only the interface and `any` write
//! (`object_views::check_frozen`): `Object.freeze` sets the mark through the interface value
//! (velt_vir `frozen_mark.rs`).
//!
//! In a program that makes proxies or views, `Object.freeze` of a typed proxy or a view marks the object
//! behind it, of whatever type ([`frozen_peers`], #4730): the types it may be of keep the mark
//! too, and those it is seen as test it. They are keyed apart ([`PEER`]): a write of one that
//! can't be tested goes on untested, as in a program that doesn't freeze them.

use crate::units::asked::Question;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::asked_facts::Asked;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::object_copies::{holds_by, Seen};

/// Starts the key (`Assumed::frozen`) of a type that keeps the mark only for the proxies and
/// views of it, or it is one of (module docs).
const PEER: &str = "~";

/// Does the program's own source name a method of `Object` that freezes, or that asks for it?
fn freezes_written(cx: &Ctx) -> bool {
    use velt_syntax::{ast, visit};
    struct Find(bool);
    impl<'a> visit::Visit<'a> for Find {
        fn expr(&mut self, e: &'a ast::Expr) {
            if let ast::ExprKind::Member { prop, .. } = &e.kind {
                self.0 |= matches!(&*prop.name, "freeze" | "isFrozen" | "isSealed");
            }
        }
    }
    cx.modules.iter().filter(|m| !m.is_std).any(|m| {
        let mut f = Find(false);
        visit::walk_module(&m.ast, &mut f);
        f.0
    })
}

/// The key of `key`'s type where it keeps the mark only for the proxies and views of it.
pub(crate) fn peer(key: &str) -> String {
    format!("{PEER}{key}")
}

/// The freezable types the bodies as they are make, which this round doesn't know: what its end
/// would find (`object_copies::check`), asked before anything after the bodies
/// (`crate::asked_facts`). What the check of the copies reports is reported there.
pub(crate) fn found_early(cx: &mut Ctx) -> Vec<String> {
    let freezes = !cx.objects.frozen_defs.is_empty()
        || !cx.object_copies.frozen.is_empty()
        || !cx.objects.frozen_found.is_empty()
        || !cx.objects.is_frozen_types.is_empty();
    if !freezes {
        return vec![];
    }
    let copies = crate::json::looks_early(cx);
    // The bodies found the arrays themselves (`body::expr::frozen_array`).
    let (before, had) = (cx.diags.len(), cx.objects.frozen_found.clone());
    crate::object_copies::check_freezes(cx, copies);
    cx.diags.truncate(before);
    let found = std::mem::replace(&mut cx.objects.frozen_found, had);
    let keys = &cx.objects.frozen_keys;
    // One known to be frozen itself, or as a peer, is not found anew as a peer.
    let new = |k: &String| match k.strip_prefix(PEER) {
        Some(own) => !keys.contains(own),
        None => !keys.contains(k) || keys.contains(&peer(k)),
    };
    let mut found: Vec<String> = found.into_iter().filter(new).collect();
    found.sort_unstable();
    found
}

/// The rest of the round, and the rounds after it, have the types `found` as freezable too.
pub(crate) fn assume_more(cx: &mut Ctx, found: Vec<String>) {
    let keys = &mut cx.objects.frozen_keys;
    for k in found.iter().filter(|k| !k.starts_with(PEER)) {
        keys.remove(&peer(k));
        keys.insert(k.clone());
    }
    for k in &found {
        if let Some(own) = k.strip_prefix(PEER).filter(|own| !keys.contains(*own)) {
            keys.insert(own.to_string());
            keys.insert(k.clone());
        }
    }
    cx.again.frozen.extend(found);
}

impl Ctx<'_> {
    /// May this round find more freezable types once its bodies are checked, and check those again
    /// that asked (`crate::asked_facts`)? Not in a program that never writes `Object.freeze`.
    pub(crate) fn may_find_frozen(&self) -> bool {
        self.body_records.is_some()
            && !self.for_reload.keeps
            && *self
                .again
                .freezes_written
                .get_or_init(|| freezes_written(self))
    }

    /// The key of object type `d` that stays the same from round to round (a `DefId` of an
    /// anonymous type may not): the type as shown, over its type parameters. Two types shown
    /// the same way share a key, so both are freezable: that only tests more writes.
    pub(crate) fn frozen_key(&mut self, d: DefId) -> Option<String> {
        let n = self.adt(d)?.generics.names.len();
        let args: Vec<TyId> = (0..n as u32).map(|i| self.ty.param(i)).collect();
        let t = self.ty.intern(TyKind::Adt(d, args));
        // Over the def's own parameters, shown without the names a function being checked gives
        // its own (`display_params`): the same key in a generic body and after it.
        let names = std::mem::take(&mut self.display_params);
        let key = self.display(t);
        self.display_params = names;
        Some(key)
    }

    /// Is `t` (an object type, or the payload of `T | null` of one) one this round tests the
    /// writes of: a freezable type (module docs)?
    pub(crate) fn frozen_checked(&mut self, t: TyId) -> bool {
        let t = self.ty.opt_payload(t).unwrap_or(t);
        let TyKind::Adt(d, _) = *self.ty.kind(t) else {
            return false;
        };
        if !self.is_object_type(t) && !self.marked_literal(t) {
            return false;
        }
        self.ask(Question::Freezes);
        if self.objects.frozen_keys.is_empty() && !self.may_find_frozen() {
            return false;
        }
        let Some(key) = self.frozen_key(d) else {
            return false;
        };
        let known = self.objects.frozen_keys.contains(&key);
        if !known && self.may_find_frozen() {
            self.asked_facts.push(Asked::Frozen(key));
        }
        known
    }

    /// `Object.freeze`, `Object.isFrozen` or a write's test of a freezable `t` that may be a typed
    /// proxy or a view asks the object behind it (velt_vir `frozen_mark.rs`): the hook that finds
    /// it, and the one that names what refused a write through a proxy.
    pub(crate) fn frozen_through_proxy(&mut self, span: velt_common::Span) {
        use velt_common::std_hooks::{hook_index, HOOKS};
        self.write_refusals = true;
        if self.sees_through_objects() {
            self.hook_fn(&HOOKS[hook_index::proxy_innermost], span);
            self.set_refusal(span);
        }
    }

    /// Demands the hook that gives the message of a refused write through a proxy.
    pub(crate) fn set_refusal(&mut self, span: velt_common::Span) {
        use velt_common::std_hooks::{hook_index, HOOKS};
        self.hook_fn(&HOOKS[hook_index::proxy_set_refused], span);
        self.hook_fn(&HOOKS[hook_index::proxy_write_innermost], span);
    }

    /// Does the freezable type `t` keep the mark only for proxies and views (module docs)?
    pub(crate) fn frozen_peer(&mut self, t: TyId) -> bool {
        let t = self.ty.opt_payload(t).unwrap_or(t);
        let TyKind::Adt(d, _) = *self.ty.kind(t) else {
            return false;
        };
        (self.frozen_key(d))
            .is_some_and(|k| self.objects.frozen_keys.contains(&format!("{PEER}{k}")))
    }

    /// Is `t` the hidden struct of an object literal with methods, without type parameters
    /// (`Ctx::literal_struct`), that stays a struct (no method uses `this`, which makes it a
    /// class): its objects can keep a mark when its interface value is frozen (module docs).
    pub(crate) fn marked_literal(&self, t: TyId) -> bool {
        self.literal_struct(t)
            && matches!(self.ty.kind(t), TyKind::Adt(d, _)
                if self.adt(*d).is_some_and(|a| a.kind == crate::hir::AdtKind::Struct))
    }

    /// Can values of `t` carry a frozen mark: an object type (module docs)?
    pub(crate) fn may_be_freezable(&mut self, t: TyId) -> bool {
        let t = self.ty.opt_payload(t).unwrap_or(t);
        matches!(self.ty.kind(t), TyKind::Adt(..)) && self.is_object_type(t)
    }

    /// Record object type `t` (with the types sharing its storage) as freezable, for the next
    /// round's check (module docs).
    pub(crate) fn found_freezable(&mut self, t: TyId) {
        let t = self.ty.opt_payload(t).unwrap_or(t);
        let TyKind::Adt(d, _) = *self.ty.kind(t) else {
            return;
        };
        if let Some(key) = self.frozen_key(d) {
            self.objects.frozen_found.insert(key);
        }
    }
}

/// The object types whose objects a value of the frozen type `t` may be a proxy or a view of:
/// those of values converted to `any` (`seen`) that share a field with `t`, or any where `t`
/// requires none. And those that see an object of `t` or of one of those: converted from a
/// dynamic value, sharing a field with it (module docs).
pub(crate) fn frozen_peers(
    cx: &mut Ctx,
    t: TyId,
    seen: &[(TyId, velt_common::Span, Seen)],
) -> Vec<TyId> {
    let names = |cx: &Ctx, t: TyId| -> Vec<String> {
        match *cx.ty.kind(t) {
            TyKind::Adt(d, _) => (cx.adt(d).into_iter())
                .flat_map(|a| a.fields.iter().map(|f| f.name.clone()))
                .collect(),
            _ => vec![],
        }
    };
    let mut own = names(cx, t);
    // Any object is a `{ name?: string }`.
    let required = match *cx.ty.kind(t) {
        TyKind::Adt(d, _) => cx
            .adt(d)
            .is_none_or(|a| a.fields.iter().any(|f| !f.optional)),
        _ => true,
    };
    let mut out: Vec<TyId> = vec![];
    let of = |how: fn(Seen) -> bool| seen.iter().filter(move |s| how(s.2)).map(|s| s.0);
    let mut types: Vec<TyId> = of(|h| matches!(h, Seen::Dynamic(_))).collect();
    let mut views: Vec<TyId> = of(|h| h == Seen::FromDynamic).collect();
    views.extend(&cx.object_impls.views.targets);
    if cx.object_impls.views.expected {
        // An object within a viewed one is seen as a view of it too (`w.part.x = 1`).
        views.extend(&cx.object_impls.views.elements);
        types = held(cx, types);
        views = held(cx, views);
    }
    let objects = types.len();
    types.extend(views);
    let mut asked = FxHashSet::default();
    for (i, x) in types.into_iter().enumerate() {
        if i == objects {
            asked.clear();
            own.extend(out.iter().flat_map(|&o| names(cx, o)));
        }
        let x = cx.ty.opt_payload(x).unwrap_or(x);
        if x != t
            && asked.insert(x)
            && !out.contains(&x)
            && cx.may_be_freezable(x)
            && !cx.has_type_params(x)
            && !cx.declared_by_std(x)
            && (!required || names(cx, x).iter().any(|n| own.contains(n)))
        {
            out.push(x);
        }
    }
    out
}

/// `types`, and the types of what their values hold, each once.
fn held(cx: &mut Ctx, types: Vec<TyId>) -> Vec<TyId> {
    let (mut out, mut looked) = (vec![], FxHashSet::default());
    for t in types {
        let mut note = |_: &mut Ctx, x: TyId| {
            out.push(x);
            false
        };
        holds_by(cx, t, &mut note, &mut looked);
    }
    out
}

/// Record `peers`, with the types sharing their storage, as freezable for the next round, apart
/// from the types the program itself freezes (module docs).
pub(crate) fn found_peers(cx: &mut Ctx, peers: &[TyId]) {
    for t in with_related(cx, peers) {
        let TyKind::Adt(d, _) = *cx.ty.kind(t) else {
            continue;
        };
        if let Some(key) = cx.frozen_key(d) {
            cx.objects.frozen_found.insert(format!("{PEER}{key}"));
        }
    }
}

/// Close the freezable types found this round over the object types sharing their storage, for
/// the next round (module docs).
pub(crate) fn close_over_views(cx: &mut Ctx, found: &[TyId]) {
    for t in with_related(cx, found) {
        cx.found_freezable(t);
    }
}

/// `types`, and the object types sharing the storage of one (`object_copies::related`).
fn with_related(cx: &mut Ctx, types: &[TyId]) -> Vec<TyId> {
    let mut out = types.to_vec();
    if types.is_empty() {
        return out;
    }
    let defs: Vec<DefId> = (crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT)
        .into_iter())
    .map(|i| DefId(i as u32))
    .collect();
    // Two object types are related only where their fields have the same names, or where both
    // mention an extended layout (`object_copies::related`): each is compared with those, not
    // with every object type of the program.
    let names = |cx: &Ctx, t: TyId| -> Option<Vec<String>> {
        let TyKind::Adt(d, _) = *cx.ty.kind(t) else {
            return None;
        };
        let a = cx.adt(d).filter(|_| cx.is_object_type(t))?;
        let mut names: Vec<String> = a.fields.iter().map(|f| f.name.clone()).collect();
        names.sort_unstable();
        Some(names)
    };
    let mut objects: Vec<TyId> = vec![];
    let mut alike: FxHashMap<Vec<String>, Vec<usize>> = FxHashMap::default();
    let mut extended: Vec<usize> = vec![];
    for d in defs {
        // A generic one over its own type parameters: the key covers every instance.
        let Some(n) = cx.adt(d).map(|a| a.generics.names.len()) else {
            continue;
        };
        let args: Vec<TyId> = (0..n as u32).map(|i| cx.ty.param(i)).collect();
        let t = cx.ty.intern(TyKind::Adt(d, args));
        if let Some(own) = names(cx, t) {
            alike.entry(own).or_default().push(objects.len());
            if cx.in_family(t) {
                extended.push(objects.len());
            }
            objects.push(t);
        }
    }
    // What each is laid out as, looked up once.
    let laid: Vec<TyId> = (objects.iter())
        .map(|&o| crate::object_copies::laid_out(cx, o))
        .collect();
    let mut asked: FxHashSet<TyId> = FxHashSet::default();
    let mut taken = vec![false; objects.len()];
    for &f in types {
        // Many frozen types have the same peers.
        if !asked.insert(f) {
            continue;
        }
        let near: Vec<usize> = match names(cx, f) {
            Some(own) => {
                let same = alike.get(&own).into_iter().flatten();
                let layouts = extended.iter().filter(|_| cx.in_family(f));
                same.chain(layouts).copied().collect()
            }
            None => (0..objects.len()).collect(),
        };
        let of = crate::object_copies::laid_out(cx, f);
        for i in near {
            let (o, at) = (objects[i], laid[i]);
            crate::check_work::add_frozen_pair();
            if o != f && !taken[i] && crate::object_copies::related_as(cx, (o, at), (f, of)) {
                taken[i] = true;
                out.push(o);
            }
        }
    }
    out
}

/// The program's freezable types (`hir::Program::freezable`): the object types whose keys this
/// round assumed.
pub(crate) fn finish(cx: &mut Ctx) {
    if cx.objects.frozen_keys.is_empty() {
        return;
    }
    let mut generic_fields: Vec<Vec<String>> = vec![];
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        let d = DefId(i as u32);
        let Some(n) = cx.adt(d).map(|a| a.generics.names.len()) else {
            continue;
        };
        let args: Vec<TyId> = (0..n as u32).map(|i| cx.ty.param(i)).collect();
        let t = cx.ty.intern(TyKind::Adt(d, args));
        if (cx.is_object_type(t) || cx.marked_literal(t))
            && cx
                .frozen_key(d)
                .is_some_and(|k| cx.objects.frozen_keys.contains(&k))
        {
            cx.objects.freezable.insert(d);
            // Each value has a count word for the mark (hir_encodings.md "Sharing"); of a
            // generic object type, each instance's (velt_vir `Boxing::initial`).
            if !cx.counted_objects.contains(&t) {
                cx.counted_objects.push(t);
            }
            if n > 0 {
                let mut names: Vec<String> = (cx.adt(d).into_iter())
                    .flat_map(|a| a.fields.iter().map(|f| f.name.clone()))
                    .collect();
                names.sort();
                generic_fields.push(names);
            }
        }
    }
    if generic_fields.is_empty() {
        return;
    }
    // Lowering lays out an instance of a generic object type as the object type of its shape
    // when the program has one (velt_vir `Cx::canon`): those with the same fields keep the mark
    // too (sharing a key with an instance only tests more writes).
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        let d = DefId(i as u32);
        let Some(a) = cx.adt(d) else {
            continue;
        };
        if !a.generics.names.is_empty() || cx.objects.freezable.contains(&d) {
            continue;
        }
        let mut names: Vec<String> = a.fields.iter().map(|f| f.name.clone()).collect();
        names.sort();
        let t = cx.ty.intern(TyKind::Adt(d, vec![]));
        if cx.is_object_type(t) && generic_fields.contains(&names) {
            cx.objects.freezable.insert(d);
            if !cx.counted_objects.contains(&t) {
                cx.counted_objects.push(t);
            }
            // Its writes test the mark from the next round on (`Ctx::frozen_checked`), as those
            // of an object type a frozen one is related to (`close_over_views`).
            cx.found_freezable(t);
        }
    }
}

/// Did this round find freezable types the round didn't know (`Assumed::frozen`)? Then they
/// are assumed from the next round on, which is checked again (`crate::rounds`).
pub(crate) fn grown(cx: &mut Ctx, assumed: &mut Vec<String>) -> bool {
    let found = std::mem::take(&mut cx.objects.frozen_found);
    let new: Vec<String> = found.into_iter().filter(|k| !assumed.contains(k)).collect();
    if new.is_empty() {
        return false;
    }
    assumed.extend(new);
    assumed.sort();
    true
}

/// Start a round with the freezable types the rounds before found (`Assumed::frozen`).
pub(crate) fn assume(cx: &mut Ctx, assumed: &[String]) {
    cx.objects.frozen_keys = assumed.iter().cloned().collect::<FxHashSet<_>>();
    for k in assumed {
        // Kept with its mark too, unless the program freezes the type itself.
        if let Some(key) = k.strip_prefix(PEER) {
            if assumed.iter().any(|a| a == key) {
                cx.objects.frozen_keys.remove(k);
            }
            cx.objects.frozen_keys.insert(key.to_string());
        }
    }
}
