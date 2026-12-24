//! Object values converted by copying their fields (`body::expr::object_copy`): an object type
//! where another object type with the same fields in another order (#651), or with only some
//! of its fields (#650), is expected. TypeScript passes the same object; Velt's object types have
//! fixed layouts, so the converted value is a new object holding the same field values (nested
//! objects are shared, not copied). Once the program is checked, a conversion is an error where
//! the program could tell the copy from the original:
//!
//! - it assigns one of the copied fields, or an optional field the source doesn't have, on a
//!   value of either type (one object would miss it);
//! - it compares values of the converted-to type with `===`, also as a member of a union such
//!   as `A | null` (two copies of one object are not `===`), or uses them as keys of a `Map`,
//!   `Set`, weak map, weak set or weak reference;
//! - it converts a value whose type holds the converted-to type to a dynamic type (`any`,
//!   `unknown`, `object`, `Function`) and compares dynamic values by identity somewhere: `===`
//!   or `==` of them, or a `Map`, `Set`, `WeakMap`, `WeakSet` or `WeakRef` keyed by them;
//! - it prints, serializes (`JSON.stringify`) or lists the keys (`Object.keys`) of a value whose
//!   type holds the converted-to type (Node shows the original's keys, in its order);
//! - it spreads a value of the converted-to type into an object literal and then prints,
//!   serializes, lists the keys of, tests with `in`, converts to a dynamic type or spreads again
//!   (where the result's type is not known) a value holding that literal, or converts it by copy
//!   in turn and shows that: Node's spread copies the original's fields, all of them, in its
//!   order (`derived_targets`; reading or writing the literal's fields shows nothing, as it is a
//!   new object in Node too);
//! - it tests a value of the converted-to type for a key the copy left out (`"y" in p`).
//!
//! The fix keeps Node's behavior: an object literal with the fields (`{ a: x.a }`) is a new
//! object in TypeScript too. Generic code is checked where it has concrete types (`JSON.stringify` everywhere).
//!
//! In a program with typed proxies (#823) an object type can hold a view of another object
//! (velt_vir lower/any_view.rs), so a conversion that a write, an identity test or `in` could tell
//! from a copy is no error: it is the conversion through `any` a view comes from (`AnyTo(to, x as
//! any)`), and its reads and writes go to the one object, as in Node. The other conversions stay
//! copies, which cost a view's field access nothing. What prints, serializes or spreads a value
//! goes by its static type, so a view would show too few fields: those stay as above, or
//! `Conversion::ProxyOnly` where no object literal builds the source type (a proxy keeps its
//! identity through it, a plain value throws a `TypeError`).
//!
//! A record has no view by a cast of a typed value: `x as Record<K, V>` of an object with fields
//! is a copy too (`Copy::record`), an error once the program writes to such a record or to a field
//! of `x`'s type. Converted through `any` (`x as unknown as Record<string, V>`) it is a view
//! (velt_vir lower/record_view.rs, #4809), and a write through one counts as one through `any`
//! for the freeze checks (`Write::view`).

mod assign;
mod codec;

use std::cell::RefCell;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::copy_flow::{CopyFlow, Store};
use crate::ctx::Ctx;
pub(crate) use crate::fresh_returns::Holder;
use crate::hir::{DefId, LocalId, TyId, TyKind};
use crate::object_views::Why;

mod call_local;
mod sees;
mod verdict;
mod view_spreads;
use sees::sees;
use verdict::Verdict;
pub(crate) use view_spreads::ViewCast;
mod added_hidden;
mod alike;
mod derived;
pub(crate) mod record_views;
mod record_widen;
mod report;
pub(crate) mod units_reached;
use report::{look_words, report_seen, report_write, with_notes};

/// One conversion that copied the fields `fields` of a `from` value into a new `to`.
#[derive(Clone)]
pub(crate) struct Copy {
    pub from: TyId,
    pub to: TyId,
    pub fields: Vec<String>,
    /// The optional fields of `to` the source doesn't have: the copy leaves them absent.
    pub absent: Vec<String>,
    pub span: Span,
    /// The source as written (`ab`, `p.owner`), for the fix.
    pub source: Option<String>,
    /// The source is a literal nothing else refers to: only the copy's shape can show.
    pub fresh: bool,
    /// The copy has the source's fields in the source's order, of the same types: of a fresh
    /// source, printing, serializing, listing the keys of or spreading the copy shows what the
    /// original would (an optional field the source lacks is absent in the copy).
    pub in_order: bool,
    /// Made per instantiation of a generic body (`T & { tag }` as `T`, lowered from an
    /// `Upcast`): [`CopyFlow`] does not follow it, so any value converted to a dynamic type
    /// whose type holds `to` may be it.
    pub generic: bool,
    /// `x as Record<K, V>` of an object with fields: the record holds a copy of the fields, and
    /// has no view (`FnCx::comparable_cast`).
    pub record: bool,
    /// Made by a generic `Object.assign` (`Ctx::reduce_assign`): the copy has the sources'
    /// fields too, which Node's target has as well (`assign::source_seen`).
    pub assign: bool,
}

/// An assignment to field `name` of a value of type `ty` (`None`: a type parameter's, which may
/// be any object type, or one written through `any`; an empty `name`: a key known only at run
/// time, which may name any field).
#[derive(Clone)]
pub(crate) struct Write {
    pub ty: Option<TyId>,
    pub name: String,
    pub span: Span,
    /// Written through `any` (`x.f = v`, `x[k] = v`, `Reflect.set` with `x: any`): it reaches
    /// only objects the program converts to a dynamic type (`Seen::Dynamic`), or holds in one.
    pub dynamic: bool,
    /// An assignment of a field the next round can check against a frozen mark
    /// (`crate::freezable`, `FnCx::frozen_write_check`): `o.f = v` and its compound forms.
    pub checkable: bool,
    /// A keyed write or delete through a record with `string` keys, which may be a view of an
    /// object an `any` holds (`dynamic` too): for the freeze checks only
    /// (`object_views`), as the copy checks never followed writes through views.
    pub view: bool,
    /// Written through interface `I` (`x.f = v` of an `x: I`, or of a type parameter bounded by
    /// `I`): it reaches only objects of types converted to `I`, to an interface extending it or
    /// to one converted to it (`object_views::iface_reaches`); read by the freeze checks only.
    pub iface: Option<DefId>,
    /// A `view` write through a local of the function it is written in or a module constant. One
    /// only ever given new records (`{}`, `null`) holds no view, so the write reaches no other
    /// object (`crate::fresh_returns::fresh_record_holder`).
    pub holder: Option<Holder>,
}

/// How a program looks at a value (other than reading its fields).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Seen {
    /// `console.log`.
    Printed,
    /// `JSON.stringify`.
    Serialized,
    /// `Object.keys`.
    Keys,
    /// `===` / `!==`.
    Identity,
    /// `{ ...x }`: the top-level fields, into an object literal of the given type when it is
    /// known (`FnCx::spread_object`; a spread in generic code or in JSX props has none).
    Spread(Option<TyId>),
    /// `"k" in x` for a key `x`'s type lacks: `Copies::in_keys[i]`.
    In(u32),
    /// `k in x` with a key known only at run time: it may be any name the value has.
    InAny,
    /// `x.k` / `x["k"]` of a dynamic value (`Copies::in_keys[i]`); `ReadAny`: `x[k]`, `k` known
    /// only at run time. A copy that lacks the key reads `undefined`, Node the original's field.
    Read(u32),
    ReadAny,
    /// A dynamic value converted to this type (`AnyTo`): it may be any object a write through
    /// `any` reaches.
    FromDynamic,
    /// A value converted to a dynamic type (`ToDyn` of `Program::any_impl`), from where
    /// `Copies::dyn_sources[i]` says.
    Dynamic(u32),
    /// A key compared by identity: of a weak operation, or of a `Map` or `Set` (whose objects
    /// compare by identity, as with `===`).
    Key,
}

/// The conversions, field writes and looks seen so far.
#[derive(Clone, Default)]
pub(crate) struct Copies {
    pub copies: Vec<Copy>,
    pub writes: Vec<Write>,
    pub seen: Vec<(TyId, Span, Seen)>,
    /// The keys of `Seen::In` (only ever added to).
    pub in_keys: Vec<String>,
    /// `"k" in x` tests of an optional field without a presence flag: the field, the type of
    /// `x` and the test (`crate::absent_fields`).
    pub in_optional: Vec<(String, TyId, Span)>,
    /// The optional fields without a presence flag an object literal's property gives a value
    /// that may be null, by name (`crate::absent_fields`).
    pub null_literals: Vec<(String, Span)>,
    /// Writes to a record (`r[k] = v`, `delete r[k]`), which a record cast's copy would miss.
    pub record_writes: Vec<(TyId, Span)>,
    /// Casts that make a view of another object (`FnCx::comparable_cast`, `FnCx::assignable_view`).
    pub view_casts: Vec<ViewCast>,
    /// The pairs of object types being compared as a view (`FnCx::comparable_cast`): recursive
    /// types compare as TypeScript's assume-true does.
    pub view_pairs: Vec<(TyId, TyId)>,
    /// The program's own code constructs a `Proxy` (#823): views and `Conversion::ProxyOnly`
    /// (module docs).
    pub proxies: bool,
    /// Where the value of each `Seen::Dynamic` conversion may come from.
    pub dyn_sources: Vec<Vec<Store>>,
    /// The looks at a dynamic value itself (`k in x`, `Object.keys(x)`, `x.k` of an `any` `x`) by
    /// span, with the `dyn_sources` index of where it may come from: it shows only such copies.
    pub dyn_looks: Vec<(Span, u32)>,
    /// Whether the program's own code has a `new Proxy(...)` (`FnCx::constructs_proxies`),
    /// once asked.
    pub makes_proxies: Option<bool>,
    /// Whether one of those has a handler that is not an empty object literal
    /// (`FnCx::program_has_traps`), once asked.
    pub trap_proxies: Option<u16>,
    /// The program's own code converts a dynamic value to a record with `string` keys: a record
    /// may be a view, and a write through one reaches an object (`Write::view`).
    pub dynamic_records: bool,
    /// Frozen objects seen as a type whose fields can be written (`object_views::check_frozen`).
    pub frozen: Vec<Frozen>,
    /// `Object.defineProperty(x, KEY, …)` of a symbol brand on a local `x`: the key's span (the
    /// write's), where `x` is declared, and its function and local when `x` is a `const` of a
    /// function with a body def. A brand defined before the same local is frozen (`Frozen::place`) is not a write to
    /// the frozen object, nor is one on a `const` local holding a new object, which is that
    /// object's only (`object_views::check_frozen`).
    pub defines: Vec<Define>,
    /// Spreads in generic code as their instantiations reduce them (`Ctx::reduce_spread`): a part's
    /// type, where the spread is written and the object type it makes. Reductions are kept once
    /// made, so these are never rolled back; [`check`] adds them as `Seen::Spread(Some(_))`.
    pub type_spreads: Vec<(TyId, Span, TyId, Vec<String>)>,
    /// Per spread in an object literal (by its span): the fields the literal writes after it
    /// (`FnCx::spread_object`). Keyed by span, so a recheck writes the same entry again.
    pub spread_after: FxHashMap<Span, Vec<String>>,
    /// The record copies that are views of the record instead (`record_views`).
    pub record_views: record_views::RecordViews,
}

/// A symbol brand defined on a local (`Copies::defines`): the key's span, where the local is
/// declared, and its function and local when it is a `const` of a function with a body def.
pub(crate) type Define = (Span, Span, Option<(DefId, LocalId)>);

/// An object `Object.freeze` froze, seen as type `to` whose fields can be written: an error once
/// the program writes one of them (`object_views::check_frozen`), as Node throws there.
#[derive(Clone)]
pub(crate) struct Frozen {
    /// The frozen object's type: an `Object.freeze` result's readonly type, or the type of the
    /// value an `Object.freeze(x)` froze (`existing`).
    pub from: TyId,
    pub to: TyId,
    pub span: Span,
    /// `Object.freeze(x)` of a value made before (not an object literal): it keeps its type.
    pub existing: bool,
    /// `x` a `const` local of the function the freeze is in: where it is declared
    /// (`Copies::defines`).
    pub place: Option<Span>,
}

impl Copies {
    /// How many of each there are now (`body::recheck::Lens`).
    pub(crate) fn mark(&self) -> [usize; 9] {
        [
            self.copies.len(),
            self.writes.len(),
            self.seen.len(),
            self.in_optional.len(),
            self.null_literals.len(),
            self.record_writes.len(),
            self.view_casts.len(),
            self.frozen.len(),
            self.defines.len(),
        ]
    }

    /// Drop what was added since `mark`.
    pub(crate) fn rollback(&mut self, mark: [usize; 9]) {
        self.copies.truncate(mark[0]);
        self.writes.truncate(mark[1]);
        self.seen.truncate(mark[2]);
        self.in_optional.truncate(mark[3]);
        self.null_literals.truncate(mark[4]);
        self.record_writes.truncate(mark[5]);
        self.view_casts.truncate(mark[6]);
        self.frozen.truncate(mark[7]);
        self.defines.truncate(mark[8]);
    }

    /// The index of key `k` in `in_keys` (for `Seen::In`).
    pub(crate) fn in_key(&mut self, k: &str) -> u32 {
        match self.in_keys.iter().position(|x| x == k) {
            Some(i) => i as u32,
            None => {
                self.in_keys.push(k.to_string());
                (self.in_keys.len() - 1) as u32
            }
        }
    }

    /// The program looks at a value of type `t` at `span`.
    pub(crate) fn observe(&mut self, t: TyId, span: Span, how: Seen) {
        self.seen.push((t, span, how));
    }

    /// The spreads at `looks` (each the range of `seen` its source added, and its span) went into
    /// an object literal of type `into`.
    pub(crate) fn spread_into(&mut self, looks: &[(usize, usize, Span)], into: TyId) {
        for &(from, to, at) in looks {
            let end = to.min(self.seen.len());
            for s in self.seen[from.min(end)..end].iter_mut() {
                if s.1 == at && s.2 == Seen::Spread(None) {
                    s.2 = Seen::Spread(Some(into));
                }
            }
        }
    }
}

/// The conversions and looks recorded so far, taken for [`check`]. std's unit keeps them for the
/// app's check (`units::Summaries::copies`).
fn taken(cx: &mut Ctx) -> Copies {
    let copies = std::mem::take(&mut cx.object_copies);
    if cx.units_stage == crate::units::Stage::Std {
        cx.unit_sums.copies = copies.clone();
    }
    copies
}

/// Report the conversions whose copy the program could tell from the original (module docs).
pub(crate) fn check(cx: &mut Ctx) {
    let Copies {
        copies,
        seen,
        in_keys,
        proxies,
        dyn_sources,
        dyn_looks,
        record_writes,
        mut view_casts,
        writes,
        frozen,
        defines,
        type_spreads,
        spread_after,
        dynamic_records,
        mut record_views,
        ..
    } = {
        let mut c = taken(cx);
        units_reached::drop_unreached(cx, &mut c);
        c
    };
    // Which writes there are decides which objects may be views (`Ctx::views_changed`).
    if cx.object_impls.views.asked() {
        let std: FxHashSet<_> = (cx.modules.iter().filter(|m| m.is_std))
            .map(|m| m.file)
            .collect();
        cx.object_impls.views.writes = (writes.iter())
            .filter(|w| !std.contains(&w.span.file))
            .map(|w| (w.ty, w.name.clone(), w.dynamic || w.view))
            .collect();
        if !cx.object_impls.views.elements.is_empty() {
            cx.object_impls.views.element_writes = crate::element_flow::element_writes(cx, &writes);
        }
    }
    // Writes through record views count for the freeze checks only (`Write::view`): in the
    // copy checks each would cost a walk of every value seen as `any`. And only where a record
    // can be a view at all: the program converts a dynamic value to one.
    let frozen_writes: Vec<Write> = (writes.iter())
        .filter(|w| !w.view || dynamic_records)
        .cloned()
        .collect();
    let frozen_writes = crate::fresh_returns::reaching_writes(cx, frozen_writes);
    let writes: Vec<Write> = writes.into_iter().filter(|w| !w.view).collect();
    let mut copies = copies;
    let mut seen = seen;
    seen.extend(
        (type_spreads.iter()).map(|&(part, at, into, _)| (part, at, Seen::Spread(Some(into)))),
    );
    added_hidden::check(cx, &seen);
    // The spreads into a literal of a known type, with what each literal writes after them.
    let generic: Vec<(TyId, Span)> = type_spreads.iter().map(|t| (t.0, t.1)).collect();
    let mut spreads: Vec<derived::SpreadInto> = (seen.iter())
        .filter_map(|&(part, at, how)| match how {
            Seen::Spread(Some(into)) => Some((part, at, into)),
            _ => None,
        })
        .filter(|s| !type_spreads.iter().any(|t| t.1 == s.1 && t.0 == s.0))
        .map(|(part, at, into)| derived::SpreadInto {
            part,
            at,
            into,
            after: spread_after.get(&at).cloned().unwrap_or_default(),
        })
        .collect();
    spreads.extend(
        (type_spreads.into_iter()).map(|(part, at, into, after)| derived::SpreadInto {
            part,
            at,
            into,
            after,
        }),
    );
    let spans: Vec<(Span, TyId)> = copies.iter().map(|c| (c.span, c.to)).collect();
    let flow = match seen.iter().any(|s| matches!(s.2, Seen::Dynamic(_))) {
        true => CopyFlow::new(cx, &spans),
        false => CopyFlow::none(),
    };
    let lost = derived::lost_of(cx, &copies);
    let (spread_into, derived, spread_over) =
        derived::derived_targets(cx, &copies, &lost, &spreads);
    let looks = Dynamic {
        seen: &seen,
        derived,
        sources: &dyn_sources,
        at: &dyn_looks,
        flow: &flow,
        held: Default::default(),
        dynamic: Default::default(),
        generic: Default::default(),
    };
    moved_copies(cx, &mut copies, (&writes, &record_writes, &in_keys), &looks);
    // Conversions that keep the one object, as views (module docs); a type with its own
    // methods (a class) has no view, nor has a copy with no conversion in the source to rewrite.
    let views = |cx: &Ctx, c: &Copy| {
        proxies && !c.generic && !c.record && c.span != Span::DUMMY && cx.class_of(c.to).is_none()
    };
    let built = match proxies {
        true => built_types(cx),
        false => vec![],
    };
    let mut viewed: Vec<(&Copy, Why)> = vec![];
    // The copies the loop below found a write or a look for.
    let mut flagged = vec![false; copies.len()];
    // Conversions allowed only for proxies: a plain source throws instead of being copied.
    let mut strict = vec![];
    // The record copies that only live during a call (`call_local`), found once one is needed.
    let mut call_local: Option<call_local::CallLocal> = None;
    let facts = verdict::Facts {
        record_writes: &record_writes,
        writes: &writes,
        seen: &seen,
        in_keys: &in_keys,
        looks: &looks,
    };
    for (ci, c) in copies.iter().enumerate() {
        let mut found = verdict::verdict(cx, (c, ci), &facts, None);
        // A record copy passed straight to a call that only reads it: only what runs during
        // the call can tell it (`call_local`).
        if found.is_some() && c.record && !c.generic {
            if let Some(b) = call_local::during(cx, &mut call_local, &copies, c.span) {
                found = verdict::verdict(cx, (c, ci), &facts, Some(&b));
            }
        }
        if found.is_some() && record_views.takes(cx, c) {
            match record_views::misfit(cx, c, &record_writes) {
                Some(w) => record_views::report_misfit(cx, c, w),
                None => record_views.found.push(c.span),
            }
            continue;
        }
        let proxy_only = proxies && !c.record && !built.iter().any(|&t| related(cx, t, c.from));
        match found {
            None => {}
            Some(Verdict::RecordWrite(at)) => record_widen::report_write(cx, c, at),
            Some(Verdict::RecordIdentity(t, span, how)) => {
                record_widen::report_identity(cx, c, t, span, how)
            }
            Some(Verdict::RecordSeen(t, span, how)) => report_seen(cx, c, t, span, how, &in_keys),
            Some(Verdict::Write(w)) => {
                flagged[ci] = true;
                match views(cx, c) {
                    true => viewed.push((c, Why::Write(w))),
                    false if proxy_only && !c.generic => strict.push((c.span, c.to)),
                    false => report_write(cx, c, w),
                }
            }
            Some(Verdict::Seen(t, span, how)) => {
                flagged[ci] = true;
                let shown = matches!(
                    how,
                    Seen::Printed | Seen::Serialized | Seen::Keys | Seen::Spread(_)
                );
                match views(cx, c) && !shown {
                    true => viewed.push((c, Why::Seen(t, span, how))),
                    false if proxy_only && !c.generic => strict.push((c.span, c.to)),
                    false => report_seen(cx, c, t, span, how, &in_keys),
                }
            }
        }
    }
    cx.object_copies.record_views = record_views;
    let uses = view_spreads::Uses {
        casts: &view_casts,
        generic: &generic,
        writes: &writes,
        looks: &looks,
        views: &views,
    };
    view_spreads::copies_seen_through_views(cx, (&copies, &mut flagged), &mut viewed, &uses);
    if !viewed.is_empty() {
        let done = crate::object_views::convert_to_views(cx, &viewed);
        view_casts.extend(view_spreads::made(cx, &viewed, &done));
        // A conversion left a copy (no literal found for it) stays the error it was.
        for (c, why) in (viewed.iter()).filter(|(c, _)| !done.contains(&(c.span, c.to))) {
            match *why {
                Why::Write(w) => report_write(cx, c, w),
                Why::Seen(t, span, how) => report_seen(cx, c, t, span, how, &in_keys),
                Why::Viewed => view_spreads::stays_copy(&copies, &mut flagged, c),
            }
        }
    }
    // A spread whose literal declares a field the copy left out (read there, it shows the copy).
    for (ci, c) in copies.iter().enumerate() {
        if let (false, Some((at, field))) = (flagged[ci], &spread_over[ci]) {
            derived::report_spread_over(cx, c, *at, field);
            flagged[ci] = true;
        }
    }
    derived::report_looks(cx, &copies, &flagged, &spread_into, &seen, &in_keys, &looks);
    crate::object_views::check_frozen_dynamic(cx, &seen, &frozen_writes, &view_casts);
    crate::object_views::check_frozen(cx, &frozen, &seen, &frozen_writes, &defines);
    crate::object_views::check_record_sources(cx, &copies, &view_casts);
    let spread = view_spreads::Spreads {
        into: &spreads,
        generic: &generic,
    };
    view_spreads::check(
        cx,
        (view_casts, &copies),
        &spread,
        (&seen, &in_keys),
        &looks,
    );
    if !strict.is_empty() {
        mark_proxy_only(cx, &strict);
    }
}

/// Count as fresh the copies whose conversion moves a local holding a fresh value: only the copy
/// is left (`crate::moved_copies`). Asked where a write or an identity test could show a copy,
/// and kept only where nothing else does: what prints, serializes, lists the keys of, tests with
/// `in` or spreads the copy shows its fields still, which a view (in a program with proxies)
/// would keep.
fn moved_copies(
    cx: &mut Ctx,
    copies: &mut [Copy],
    (writes, record_writes, in_keys): (&[Write], &[(TyId, Span)], &[String]),
    looks: &Dynamic,
) {
    let compares = || (looks.seen.iter()).any(|s| matches!(s.2, Seen::Identity | Seen::Key));
    if writes.is_empty() && record_writes.is_empty() && !compares() {
        return;
    }
    let spans: Vec<Span> = (copies.iter())
        .filter(|c| !c.fresh && !c.generic && c.span != Span::DUMMY)
        .filter(|c| c.source.is_some())
        .map(|c| c.span)
        .collect();
    if spans.is_empty() {
        return;
    }
    let records: Vec<Span> = (copies.iter())
        .filter(|c| c.record && spans.contains(&c.span))
        .map(|c| c.span)
        .collect();
    let moved = crate::moved_copies::moved_sources(cx, &spans, &records);
    for (ci, c) in copies.iter_mut().enumerate() {
        if !moved.contains(&(c.span, c.to)) {
            continue;
        }
        c.fresh = true;
        let shown = looks.seen.iter().any(|&(t, span, how)| match how {
            Seen::Identity | Seen::Key => false,
            Seen::Spread(_) => looks.holds(cx, t, c.to) || cx.dynamic(t).is_some(),
            _ => sees(cx, (c, ci), (t, span, how), in_keys, looks),
        });
        c.fresh = !shown;
    }
}

/// Mark the conversions at `strict` (span and converted-to type) `Conversion::ProxyOnly`.
fn mark_proxy_only(cx: &mut Ctx, strict: &[(Span, TyId)]) {
    struct Mark<'a>(&'a [(Span, TyId)]);
    impl crate::visit::VisitMut for Mark<'_> {
        fn expr(&mut self, e: &mut crate::hir::Expr) {
            if let crate::hir::ExprKind::AdtLit { converted, .. } = &mut e.kind {
                if *converted == crate::hir::Conversion::Copy && self.0.contains(&(e.span, e.ty)) {
                    *converted = crate::hir::Conversion::ProxyOnly;
                }
            }
        }
    }
    each_body(cx, strict.iter().map(|s| s.0), &mut Mark(strict));
}

/// Visit the function bodies and constants' initializers that may hold the conversions at
/// `spans` ([`Ctx::defs_holding`]).
pub(crate) fn each_body(
    cx: &mut Ctx,
    spans: impl Iterator<Item = Span>,
    v: &mut dyn crate::visit::VisitMut,
) {
    let defs = cx.defs_holding(spans);
    let infos = defs.clone().into_iter().chain(cx.defs.len()..cx.info.len());
    for i in defs {
        if let Some(crate::hir::Def::Fn(f)) = &mut cx.defs[i] {
            crate::visit::block(&mut f.body.block, v);
        }
    }
    for i in infos {
        if !matches!(cx.info[i], crate::defs::DefInfo::Global(_)) {
            continue;
        }
        if let crate::defs::DefInfo::Global(g) = &mut cx.info[i] {
            if let Some(e) = &mut g.init {
                crate::visit::expr(e, v);
            }
        }
    }
}

/// An assignment to a copied or absent field of either type of `c` (number `ci`): one through
/// `any` if there is one (the order of the writes depends on the order the modules are checked
/// in).
fn assigned<'w>(
    cx: &mut Ctx,
    (c, ci): (&Copy, usize),
    writes: &'w [Write],
    looks: &Dynamic,
) -> Option<&'w Write> {
    if c.fresh {
        return None;
    }
    // A write through `any` reaches an object only once the program has made it (or a value
    // holding it) an `any`: the copy, or the original, which the copy would not follow.
    let mut reached: Option<bool> = None;
    let mut found = None;
    for w in writes {
        let hit = (w.name.is_empty() || c.fields.contains(&w.name) || c.absent.contains(&w.name))
            && w.ty
                .is_none_or(|t| related(cx, t, c.from) || related(cx, t, c.to))
            && (!w.dynamic || *reached.get_or_insert_with(|| dynamic_reaches(cx, (c, ci), looks)));
        if hit && w.name.is_empty() {
            return Some(w);
        }
        if hit && found.is_none() {
            found = Some(w);
        }
    }
    found
}

/// The dynamic conversions of a program and where their values come from.
struct Dynamic<'a> {
    seen: &'a [(TyId, Span, Seen)],
    /// The types of the object literals copies were spread into ([`derived_targets`]): a value of
    /// one may lack fields Node's object has.
    derived: Vec<TyId>,
    sources: &'a [Vec<Store>],
    /// `Copies::dyn_looks`.
    at: &'a [(Span, u32)],
    flow: &'a CopyFlow,
    /// What the type walks below found, as each copy asks them of each look at a type:
    /// [`holds`] of a type and a copy's type, whether a type can hold a dynamic value, and
    /// [`dynamic_holds`] of a generic copy, which depends only on its type.
    held: RefCell<FxHashMap<(TyId, TyId), bool>>,
    dynamic: RefCell<FxHashMap<TyId, bool>>,
    generic: RefCell<FxHashMap<TyId, bool>>,
}

impl Dynamic<'_> {
    /// May the look at `span` see copy `ci`? Only when the dynamic value it looks at may be the
    /// copy, if it is such a look (`Copies::dyn_looks`).
    fn may_see(&self, ci: usize, span: Span) -> bool {
        let mut at = (self.at.iter()).filter(|(s, _)| *s == span).peekable();
        at.peek().is_none() || at.any(|&(_, i)| self.flow.carries(ci, &self.sources[i as usize]))
    }

    /// [`holds`], remembered.
    fn holds(&self, cx: &mut Ctx, t: TyId, target: TyId) -> bool {
        if let Some(&h) = self.held.borrow().get(&(t, target)) {
            return h;
        }
        let h = holds(cx, t, target, &mut FxHashSet::default());
        self.held.borrow_mut().insert((t, target), h);
        h
    }

    /// Can a value of type `t` hold a dynamic value (`any`, `unknown`, `object`)? Remembered.
    fn holds_dynamic(&self, cx: &mut Ctx, t: TyId) -> bool {
        if let Some(&h) = self.dynamic.borrow().get(&t) {
            return h;
        }
        let is = &mut |cx: &mut Ctx, x| cx.dynamic(x).is_some();
        let h = holds_by(cx, t, is, &mut FxHashSet::default());
        self.dynamic.borrow_mut().insert(t, h);
        h
    }
}

/// Does the program convert a value that may be (or hold) the copy `c` (number `ci`) made to a
/// dynamic type?
fn dynamic_holds(cx: &mut Ctx, c: &Copy, ci: usize, looks: &Dynamic) -> bool {
    if c.generic {
        if let Some(&h) = looks.generic.borrow().get(&c.to) {
            return h;
        }
    }
    let h = looks.seen.iter().any(|&(t, _, how)| match how {
        Seen::Dynamic(i) => {
            (c.generic || looks.flow.carries(ci, &looks.sources[i as usize]))
                && looks.holds(cx, t, c.to)
        }
        _ => false,
    });
    if c.generic {
        looks.generic.borrow_mut().insert(c.to, h);
    }
    h
}

/// Does the program convert the copy `c` (number `ci`), or a value that may hold its source, to
/// a dynamic type, or a dynamic value to a type that may hold its source? Only then can a write
/// through `any` reach either object.
fn dynamic_reaches(cx: &mut Ctx, (c, ci): (&Copy, usize), looks: &Dynamic) -> bool {
    dynamic_holds(cx, c, ci, looks)
        || looks.seen.iter().any(|&(t, _, how)| {
            matches!(how, Seen::Dynamic(_) | Seen::FromDynamic)
                && holds(cx, t, c.from, &mut FxHashSet::default())
        })
}

/// Are `a` and `b` one object type, as conversions see it?
pub(crate) fn related(cx: &mut Ctx, a: TyId, b: TyId) -> bool {
    a == b || cx.canon(a) == cx.canon(b) || cx.same_layout(a, b) || alike::one_but_throws(cx, a, b)
}

/// The object types a `===` operand of type `t` may be: `t` itself, the payload of `T | null`
/// and the members of a union, but not their fields.
fn compared(cx: &mut Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> Vec<TyId> {
    if !seen.insert(t) {
        return vec![];
    }
    let parts = match cx.ty.opt_payload(t) {
        Some(p) => vec![p],
        None => match cx.union_members(t) {
            Some(members) => members,
            None => return vec![t],
        },
    };
    parts
        .into_iter()
        .flat_map(|p| compared(cx, p, seen))
        .collect()
}

/// Can a value of type `t` hold a `target` (itself, an element, a field, …)?
fn holds(cx: &mut Ctx, t: TyId, target: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    holds_by(cx, t, &mut |cx, x| related(cx, x, target), seen)
}

/// Can a value of type `t` hold a value of a type `is` accepts (itself, an element, a field, …)?
pub(crate) fn holds_by(
    cx: &mut Ctx,
    t: TyId,
    is: &mut dyn FnMut(&mut Ctx, TyId) -> bool,
    seen: &mut FxHashSet<TyId>,
) -> bool {
    if !seen.insert(t) {
        return false;
    }
    if is(cx, t) {
        return true;
    }
    // A brand (a record view, `crate::index_signatures`) holds what its base holds.
    if let Some(base) = cx.brand_base(t) {
        return holds_by(cx, base, is, seen);
    }
    let kind = cx.ty.kind(t).clone();
    let mut parts = crate::types::contents(&kind);
    if let Some(members) = cx.union_members(t) {
        parts.extend(members);
    }
    if let TyKind::Adt(d, args) = kind {
        let fields: Vec<TyId> = cx
            .adt(d)
            .map(|a| a.fields.iter().map(|f| f.ty).collect())
            .unwrap_or_default();
        parts.extend(fields.into_iter().map(|f| cx.subst(f, &args)));
    }
    parts.into_iter().any(|p| holds_by(cx, p, is, seen))
}

/// Is `t` an anonymous object type?
fn anon(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Adt(d, _) if cx.adt(*d).is_some_and(|a| a.kind == crate::hir::AdtKind::Anon))
}

/// The types of the object literals (`AdtLit`) in the program's bodies and constants. Generated
/// code is left out: the objects a generator builds (a value `JSON.parse` decodes) are made as
/// the compiler's own glue made them, which no literal of the program built.
fn built_types(cx: &mut Ctx) -> Vec<TyId> {
    struct Lits(FxHashSet<TyId>);
    impl crate::visit_ref::Visit for Lits {
        fn expr(&mut self, e: &crate::hir::Expr) {
            if let crate::hir::ExprKind::AdtLit { .. } = e.kind {
                self.0.insert(e.ty);
            }
        }
    }
    let mut v = Lits(FxHashSet::default());
    let generated: Vec<bool> = (0..cx.defs.len())
        .map(|i| match cx.info.get(i) {
            Some(crate::defs::DefInfo::Fn(f)) => cx.is_generated_module(f.module),
            _ => false,
        })
        .collect();
    for (i, d) in cx.defs.iter().enumerate() {
        if let Some(crate::hir::Def::Fn(f)) = d {
            if !generated[i] {
                crate::visit_ref::block(&f.body.block, &mut v);
            }
        }
    }
    for i in cx.info.iter() {
        if let crate::defs::DefInfo::Global(g) = i {
            if let Some(e) = &g.init {
                crate::visit_ref::expr(e, &mut v);
            }
        }
    }
    v.0.into_iter().collect()
}
