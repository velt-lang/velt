//! Spreads and rests of a type a cast makes a view of another object (`Copies::view_casts`,
//! #5679). Such a spread reads the object's keys at run time (`FnCx::proxy_source`), of which the
//! literal takes those its source's type names. Node copies the others too, so the program is an
//! error where it shows a literal without them, as for a copy that left them out ([`derived`]):
//! a view of an object whose fields its type all names is spread as in Node. The object has the
//! fields its own type names, those of a class that extends it or implements it, and those left
//! out where it was converted to that type before ([`every_field`], [`lose_through`]).
//!
//! A copy that is then seen through a view is made a view too ([`copies_seen_through_views`]): what
//! prints or serializes the view shows the object's fields, and what writes through it reaches the
//! object.
//!
//! A spread in generic code doesn't read a view's keys yet (#4711): one of a type a cast makes a
//! view of is refused.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use super::derived::{self, derived_targets, SpreadInto};
use super::{compared, look_words, related, Copy, Dynamic, Seen, Write};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::object_views::Why;

/// A cast that makes a view of another object (`Copies::view_casts`).
#[derive(Clone)]
pub(crate) struct ViewCast {
    pub span: Span,
    /// The type of the object.
    pub from: TyId,
    /// The object type it is seen as.
    pub to: TyId,
    /// The names of the object's own fields, by `from`, that `to` lacks: what a spread of the view
    /// leaves out (`view_spreads`). `None`: `from` doesn't say (a type parameter's value).
    pub lost: Option<Vec<String>>,
}

impl ViewCast {
    /// The view the conversion `c` was made.
    pub(super) fn of_copy(cx: &mut Ctx, c: &Copy) -> Self {
        ViewCast {
            span: c.span,
            from: c.from,
            to: c.to,
            lost: Some(derived::lost_fields(cx, c)),
        }
    }
}

/// The program's spreads.
pub(super) struct Spreads<'a> {
    pub into: &'a [SpreadInto],
    /// Those in generic code, at their instantiations: the part's type and where it is written.
    pub generic: &'a [(TyId, Span)],
}

/// Report the spreads that would show a view's type (module docs).
pub(super) fn check(
    cx: &mut Ctx,
    (mut casts, copied): (Vec<ViewCast>, &[Copy]),
    spreads: &Spreads,
    (seen, in_keys): (&[(TyId, Span, Seen)], &[String]),
    looks: &Dynamic,
) {
    if casts.is_empty() || !seen.iter().any(|s| matches!(s.2, Seen::Spread(_))) {
        return;
    }
    every_field(cx, &mut casts);
    lose_through(cx, &mut casts, copied);
    let mut refused: Vec<Span> = vec![];
    for &(t, at, how) in seen {
        if !matches!(how, Seen::Spread(_)) || refused.contains(&at) {
            continue;
        }
        let t = cx.ty.core(t).unwrap_or(t);
        let generic = spreads.generic.iter().any(|g| g.1 == at);
        // Where the literal's type isn't known (JSX), what it leaves out may show.
        let hit = casts.iter().find(|v| {
            let any = v.lost.as_ref().is_none_or(|l| !l.is_empty());
            (generic || v.lost.is_none() || (any && how == Seen::Spread(None)))
                && related(cx, t, v.to)
        });
        let Some(v) = hit else {
            continue;
        };
        refused.push(at);
        let shown = cx.display(v.to);
        let d = Diagnostic::error(
            format!("a spread of a `{shown}`, which a cast in this program makes a view of another object, is not supported yet"),
            at,
        )
        .with_label(v.span, "the cast");
        cx.error(d.with_note(match generic {
            true => "a spread in a generic function reads the fields of the type's own objects: write it where the type is known, or take the fields by name",
            false => "Node copies all the object's fields, and a value of this fixed shape has no place for the others: take the fields by name",
        }));
    }
    let views: Vec<(Copy, Vec<String>)> = (casts.into_iter())
        .filter_map(|v| {
            let lost = v.lost.filter(|l| !l.is_empty())?;
            Some((as_copy(cx, v.span, v.from, v.to, &lost), lost))
        })
        .collect();
    if views.is_empty() {
        return;
    }
    let (copies, lost): (Vec<Copy>, Vec<Vec<String>>) = views.into_iter().unzip();
    let (mut into, _, over) = derived_targets(cx, &copies, &lost, spreads.into);
    // A literal of the view's own type (`{ ...v }`): the look at one may be at a view, whose object
    // shows its own fields, but types don't tell the two apart.
    for (c, into) in copies.iter().zip(&mut into) {
        for s in spreads.into {
            if related(cx, s.into, c.to) && derived::spreads(cx, s.part, c.to) {
                into.push((s.into, s.at));
            }
        }
    }
    // A spread of a view reads its keys through `any`: that look is at the view, not at a literal.
    let own: FxHashSet<Span> = (spreads.into.iter())
        .filter(|s| cx.dynamic(s.part).is_none())
        .map(|s| s.at)
        .collect();
    let seen: Vec<(TyId, Span, Seen)> = (seen.iter().copied())
        .filter(|s| !(matches!(s.2, Seen::Dynamic(_)) && own.contains(&s.1)))
        .collect();
    let mut flagged: Vec<bool> = over.iter().map(Option::is_some).collect();
    for (c, o) in copies.iter().zip(&over) {
        if let Some((at, field)) = o {
            report_over(cx, c, *at, field);
        }
    }
    // One report per cast and type.
    for (i, c) in copies.iter().enumerate() {
        flagged[i] |= copies[..i].iter().any(|d| d.span == c.span && d.to == c.to);
    }
    derived::each_look(
        cx,
        (&copies, &lost),
        &flagged,
        &into,
        (&seen, in_keys),
        looks,
        &mut |cx, (c, lost), into, look| report_look(cx, c, lost, into, look, in_keys),
    );
}

/// What the program does with the objects of a copy ([`copies_seen_through_views`]).
pub(super) struct Uses<'a, 'w> {
    pub casts: &'a [ViewCast],
    /// The spreads in generic code (`Spreads::generic`).
    pub generic: &'a [(TyId, Span)],
    pub writes: &'w [Write],
    pub looks: &'a Dynamic<'a>,
    /// The object types of the literals the program writes.
    pub built: &'a [TyId],
    /// Can a copy be made a view?
    pub views: &'a dyn Fn(&Ctx, &Copy) -> bool,
}

/// Adds to `viewed` the copies whose objects a view sees as another type, also through further
/// copies, of those nothing found yet (`flagged`) that can be views, where what the program does
/// with the types an object is seen as ([`seen_as`]) tells the copy from its source
/// ([`told_through`]). One stays a copy where the program spreads its type in generic code or
/// converts it to a record, which is refused of a view, or writes a field its object lacks, which
/// only the copy has room for (#5788).
///
/// One conversion of a chain may only be a view if another is, so all of them are taken for views
/// first, and those that must stay copies are left out until none is. Returned: those left out for
/// such a write that the program tells from their source all the same, and by what. No other check
/// finds them, as each looks at one conversion.
pub(super) fn copies_seen_through_views<'c>(
    cx: &mut Ctx,
    (copies, flagged): (&'c [Copy], &mut [bool]),
    viewed: &mut Vec<(&'c Copy, Why)>,
    uses: &Uses<'_, 'c>,
) -> Vec<(&'c Copy, Why<'c>)> {
    let casts = uses.casts.iter().map(|v| (v.from, v.to));
    let sure: Vec<(TyId, TyId)> = casts
        .chain(viewed.iter().map(|v| (v.0.from, v.0.to)))
        .collect();
    if sure.is_empty() {
        return vec![];
    }
    let mut may: Vec<bool> = (copies.iter().zip(&*flagged))
        .map(|(c, f)| {
            !f && (uses.views)(cx, c)
                && !uses.generic.iter().any(|g| related(cx, g.0, c.to))
                && !(copies.iter()).any(|r| r.record && related(cx, r.from, c.to))
        })
        .collect();
    let able = may.clone();
    let mut told = vec![];
    loop {
        let mut all = sure.clone();
        all.extend((copies.iter().zip(&may)).filter_map(|(c, m)| m.then_some((c.from, c.to))));
        // Whether `c` stays a copy, and what tells it from its source where a write keeps it one.
        let stays = |cx: &mut Ctx, c: &Copy| -> (bool, Option<Why<'c>>) {
            let types = seen_as(cx, c.to, &all, false);
            let source = seen_as(cx, c.from, &all, true);
            let lacks = |cx: &mut Ctx, f: &str| {
                (std::iter::once(&c.from).chain(&source)).any(|&t| {
                    let mut views = may.iter().zip(&*flagged).map(|(m, f)| *m || *f);
                    let made = uses.built.iter().any(|&b| related(cx, b, t))
                        || (copies.iter())
                            .any(|d| !views.next().unwrap_or_default() && related(cx, d.to, t));
                    made && !names(cx, t, f)
                })
            };
            let mut near = [c.from, c.to]
                .into_iter()
                .chain(types.iter().chain(&source).copied());
            // Conversions that only see each other are no view's.
            if !near.any(|t| (sure.iter()).any(|v| related(cx, v.0, t) || related(cx, v.1, t)))
                || !told_through(cx, c, (&types, &source), uses)
            {
                return (true, None);
            }
            // A write of a key known only at run time may be one the object lacks: where nothing
            // shows the copy, it has room for any of its type.
            let unknown = c.fresh && !shows_lost(cx, c, &types, uses.looks);
            match writes_lacking(cx, c, &types, (uses.writes, unknown), &lacks) {
                true => (true, tells(cx, c, (&types, &source), uses)),
                false => (false, None),
            }
        };
        let out: Vec<usize> = (0..copies.len())
            .filter(|&i| may[i] && stays(cx, &copies[i]).0)
            .collect();
        if out.is_empty() {
            for (i, c) in copies.iter().enumerate() {
                if able[i] && !may[i] {
                    told.extend(stays(cx, c).1.map(|why| (i, why)));
                }
            }
            break;
        }
        out.into_iter().for_each(|i| may[i] = false);
    }
    for (ci, c) in copies.iter().enumerate().filter(|(i, _)| may[*i]) {
        flagged[ci] = true;
        viewed.push((c, Why::Viewed));
    }
    (told.into_iter())
        .map(|(i, why)| {
            flagged[i] = true;
            (&copies[i], why)
        })
        .collect()
}

/// The types an object of type `t` is seen as through the views `all` (from, to), and through
/// those of these. `back`: also the types it is seen as where it is made a `t`, and their views.
fn seen_as(cx: &mut Ctx, t: TyId, all: &[(TyId, TyId)], back: bool) -> Vec<TyId> {
    let mut met = vec![false; all.len()];
    let (mut out, mut at) = (vec![t], 0);
    while at < out.len() {
        let t = out[at];
        at += 1;
        for (k, &(from, to)) in all.iter().enumerate() {
            let next = match () {
                _ if met[k] => continue,
                _ if related(cx, from, t) => to,
                _ if back && related(cx, to, t) => from,
                _ => continue,
            };
            met[k] = true;
            out.push(next);
        }
    }
    out.split_off(1)
}

/// Does what the program does through the views of the objects of `c` (`types`) or of its source
/// (`source`) tell the copy from the source? It shows the fields the copy left out, also where
/// nothing uses the source again (`Copy::fresh`), or the source has a field its type doesn't name
/// and the copy's does. Where something uses it, a write of a copied field misses the other
/// object, one of a field only the copy has room for is missing where the source is shown, and an
/// identity test takes two copies of it for two objects.
fn told_through(cx: &mut Ctx, c: &Copy, (types, source): (&[TyId], &[TyId]), uses: &Uses) -> bool {
    if shows_lost(cx, c, types, uses.looks) {
        return true;
    }
    if (c.absent.iter()).any(|f| source.iter().any(|&t| names(cx, t, f))) {
        return true;
    }
    !c.fresh
        && (types
            .iter()
            .any(|&t| compared_as(cx, t, uses.looks).is_some())
            || written_through(cx, c, (types, source), uses).is_some()
            || added_through(cx, c, (types, source), uses).is_some())
}

/// Do the views of `c`'s objects (`types`) show that it left fields out?
fn shows_lost(cx: &mut Ctx, c: &Copy, types: &[TyId], looks: &Dynamic) -> bool {
    !derived::lost_fields(cx, c).is_empty() && types.iter().any(|&t| shown(cx, t, looks))
}

/// What to say tells the copy `c` from its source ([`told_through`]): a look at a view of it that
/// shows it without a field, a write or an identity test. A look at an array or an object that
/// holds such values isn't one: it may hold others.
fn tells<'c>(
    cx: &mut Ctx,
    c: &Copy,
    (types, source): (&[TyId], &[TyId]),
    uses: &Uses<'_, 'c>,
) -> Option<Why<'c>> {
    if !derived::lost_fields(cx, c).is_empty() {
        if let Some((x, at, how)) = shown_itself(cx, types, uses.looks) {
            return Some(Why::Seen(x, at, how));
        }
    }
    if c.fresh {
        return None;
    }
    let write = written_through(cx, c, (types, source), uses)
        .or_else(|| added_through(cx, c, (types, source), uses));
    if let Some(w) = write {
        return Some(Why::Write(w));
    }
    let look = types.iter().find_map(|&t| compared_as(cx, t, uses.looks));
    look.map(|(t, at, how)| Why::Seen(t, at, how))
}

/// An identity test of a value that may be a `t`.
fn compared_as(cx: &mut Ctx, t: TyId, looks: &Dynamic) -> Option<(TyId, Span, Seen)> {
    let hit = |cx: &mut Ctx, x: TyId| {
        (compared(cx, x, &mut FxHashSet::default()).into_iter()).any(|m| related(cx, m, t))
    };
    (looks.seen.iter().copied())
        .find(|&(x, _, how)| matches!(how, Seen::Identity | Seen::Key) && hit(cx, x))
}

/// Where the program prints, serializes or lists the keys of a value of one of `types`.
fn shown_itself(cx: &mut Ctx, types: &[TyId], looks: &Dynamic) -> Option<(TyId, Span, Seen)> {
    (looks.seen.iter().copied()).find(|&(x, _, how)| {
        let x = cx.ty.core(x).unwrap_or(x);
        matches!(how, Seen::Printed | Seen::Serialized | Seen::Keys)
            && types.iter().any(|&t| related(cx, x, t))
    })
}

/// A write of a field of `c` that the other object would miss: of a type its objects (`types`) or
/// its source's (`source`) are seen as, or through `any`, where one of those is made an `any`.
fn written_through<'c>(
    cx: &mut Ctx,
    c: &Copy,
    (types, source): (&[TyId], &[TyId]),
    uses: &Uses<'_, 'c>,
) -> Option<&'c Write> {
    let seen_as: Vec<TyId> = types.iter().chain(source).copied().collect();
    let named = |w: &Write| w.name.is_empty() || c.fields.contains(&w.name);
    write_of(cx, &named, &seen_as, uses)
}

/// A write, through a type the objects of `c` are seen as (`types`), of a field the source doesn't
/// have, where the program shows the source: Node lists the field there too.
fn added_through<'c>(
    cx: &mut Ctx,
    c: &Copy,
    (types, source): (&[TyId], &[TyId]),
    uses: &Uses<'_, 'c>,
) -> Option<&'c Write> {
    let sources: Vec<TyId> = source.iter().copied().chain([c.from]).collect();
    shown_itself(cx, &sources, uses.looks)?;
    write_of(cx, &|w| c.absent.contains(&w.name), types, uses)
}

/// A write that is `named` one asked for, of one of `types` or through `any`, where a value of one
/// of them is made an `any`.
fn write_of<'c>(
    cx: &mut Ctx,
    named: &dyn Fn(&Write) -> bool,
    types: &[TyId],
    uses: &Uses<'_, 'c>,
) -> Option<&'c Write> {
    let mut any: Option<bool> = None;
    uses.writes.iter().find(|w| {
        named(w)
            && match w.ty {
                Some(x) => !w.dynamic && types.iter().any(|&t| related(cx, x, t)),
                None if !w.dynamic => false,
                None => *any.get_or_insert_with(|| {
                    (uses.looks.seen.iter()).any(|&(x, _, how)| {
                        matches!(how, Seen::Dynamic(_))
                            && types.iter().any(|&t| uses.looks.holds(cx, x, t))
                    })
                }),
            }
    })
}

/// Does the program print, serialize, list the keys of or convert to a dynamic type a value that
/// may hold a `t`?
fn shown(cx: &mut Ctx, t: TyId, looks: &Dynamic) -> bool {
    (looks.seen.iter()).any(|&(x, _, how)| {
        !matches!(
            how,
            Seen::Spread(_) | Seen::Identity | Seen::Key | Seen::FromDynamic
        ) && looks.holds(cx, x, t)
    })
}

/// Does the program write a field that the source of `c` `lacks`, of the copy's type, of a type a
/// view sees it as (`seen_as`) or through `any`, where the copy has it? `unknown`: a key known only at run time counts
/// as one.
fn writes_lacking(
    cx: &mut Ctx,
    c: &Copy,
    seen_as: &[TyId],
    (writes, unknown): (&[Write], bool),
    lacks: &dyn Fn(&mut Ctx, &str) -> bool,
) -> bool {
    writes.iter().any(|w| {
        w.ty.is_none_or(|t| related(cx, t, c.to) || seen_as.iter().any(|&s| related(cx, t, s)))
            && match w.name.is_empty() {
                true => unknown,
                false => {
                    names(cx, c.to, &w.name) && !names(cx, c.from, &w.name) && lacks(cx, &w.name)
                }
            }
    })
}

/// The views the conversions `viewed` were made, of those `done`.
pub(super) fn made(
    cx: &mut Ctx,
    viewed: &[(&Copy, Why)],
    done: &FxHashSet<(Span, TyId)>,
) -> Vec<ViewCast> {
    (viewed.iter())
        .filter(|(c, _)| done.contains(&(c.span, c.to)))
        .map(|(c, _)| ViewCast::of_copy(cx, c))
        .collect()
}

/// The copy `c` of `copies` could not be made a view: nothing found it (`flagged`).
pub(super) fn stays_copy(copies: &[Copy], flagged: &mut [bool], c: &Copy) {
    let at = copies.iter().position(|d| std::ptr::eq(d, c));
    at.into_iter().for_each(|i| flagged[i] = false);
}

/// Does the cast `v` make a view of an object that may have fields its type doesn't name
/// ([`every_field`])? One converted to its type before is another cast's or a copy's loss.
pub(super) fn loses(cx: &mut Ctx, v: &ViewCast) -> bool {
    let mut one = [v.clone()];
    every_field(cx, &mut one);
    one[0].lost.as_ref().is_some_and(|l| !l.is_empty())
}

/// Add to what each cast loses the fields its object may have beyond those its type names: those
/// of the classes that extend its class, and of the types that implement its interface. An
/// interface's methods are its objects' own where one is no class.
fn every_field(cx: &mut Ctx, casts: &mut [ViewCast]) {
    for v in casts {
        let Some(mut lost) = v.lost.take() else {
            continue;
        };
        match *cx.ty.kind(v.from) {
            TyKind::Adt(d, _) => fields_below(cx, d, &mut lost),
            TyKind::Dyn(i, _) => {
                let types: Vec<TyId> = (cx.impls.iter().filter(|m| m.iface == i))
                    .map(|m| m.ty)
                    .collect();
                if types.iter().all(|&t| cx.class_of(t).is_some()) {
                    let methods: Vec<String> = (cx.iface(i).into_iter())
                        .flat_map(|i| i.methods.iter().map(|m| m.name.clone()))
                        .collect();
                    lost.retain(|f| !methods.contains(f));
                }
                for t in types {
                    if let TyKind::Adt(d, _) = *cx.ty.kind(t) {
                        fields_below(cx, d, &mut lost);
                    }
                }
            }
            _ => {}
        }
        // `#x` is no property.
        lost.retain(|f| !f.starts_with('#') && !crate::callables::is_hidden_field(f));
        lost.retain(|f| !names(cx, v.to, f));
        v.lost = Some(lost);
    }
}

/// The fields of `d` and, for a class, of those it extends and of those that extend it.
fn fields_below(cx: &Ctx, d: DefId, out: &mut Vec<String>) {
    let class = |c: DefId| (cx.adt(c)).is_some_and(|a| a.kind == crate::hir::AdtKind::Class);
    let mut all = vec![d];
    if class(d) {
        let adts = cx.adt_defs();
        all.extend((adts.iter().copied()).filter(|&s| class(s) && cx.class_extends(s, d)));
    }
    let mut base = cx.adt(d).and_then(|a| a.base);
    while let Some(TyKind::Adt(b, _)) = base.map(|t| cx.ty.kind(t)) {
        all.push(*b);
        base = cx.adt(*b).and_then(|a| a.base);
    }
    for a in all.into_iter().filter_map(|c| cx.adt(c)) {
        for f in &a.fields {
            if !out.contains(&f.name) {
                out.push(f.name.clone());
            }
        }
    }
}

/// The names of object type `t`'s own fields, sorted.
fn field_names(cx: &Ctx, t: TyId) -> Vec<String> {
    let TyKind::Adt(d, _) = *cx.ty.kind(t) else {
        return vec![];
    };
    let mut names: Vec<String> = (cx.adt(d).into_iter())
        .flat_map(|a| a.fields.iter().map(|f| f.name.clone()))
        .collect();
    names.sort_unstable();
    names
}

/// Does type `t` name field `f`?
fn names(cx: &mut Ctx, t: TyId, f: &str) -> bool {
    (cx.declared_presence(t, f)).is_some_and(|p| p != crate::symbols::Presence::No)
}

/// A view of an object that was converted to its type before, by a view or a copy (`copied`),
/// leaves out what that one left out too, unless its type names it.
fn lose_through(cx: &mut Ctx, casts: &mut [ViewCast], copied: &[Copy]) {
    let mut before: Vec<ViewCast> = casts.to_vec();
    for c in copied.iter().filter(|c| !c.record) {
        before.push(ViewCast::of_copy(cx, c));
    }
    every_field(cx, &mut before[casts.len()..]);
    // Per conversion, those into its source type. Related types have the same field names.
    let mut by_names: FxHashMap<Vec<String>, Vec<usize>> = FxHashMap::default();
    for (j, v) in before.iter().enumerate() {
        by_names.entry(field_names(cx, v.to)).or_default().push(j);
    }
    let into: Vec<Vec<usize>> = (before.iter().enumerate())
        .map(|(i, v)| {
            let same = by_names.get(&field_names(cx, v.from));
            (same.into_iter().flatten().copied())
                .filter(|&j| i != j && related(cx, v.from, before[j].to))
                .collect()
        })
        .collect();
    loop {
        let mut changed = false;
        for (i, js) in into.iter().enumerate() {
            for &j in js {
                if before[i].lost.is_none() {
                    break;
                }
                let Some(more) = before[j].lost.clone() else {
                    before[i].lost = None;
                    changed = true;
                    break;
                };
                for f in more {
                    let to = before[i].to;
                    let has = names(cx, to, &f);
                    let lost = before[i].lost.get_or_insert_default();
                    if !has && !lost.contains(&f) {
                        lost.push(f);
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    for (v, b) in casts.iter_mut().zip(before) {
        v.lost = b.lost;
    }
}

/// A view of a `from` as a `to`, which lacks its fields `lost`, as the copy that left them out.
fn as_copy(cx: &mut Ctx, span: Span, from: TyId, to: TyId, lost: &[String]) -> Copy {
    let mut c = Copy {
        from,
        to,
        fields: vec![],
        absent: vec![],
        span,
        source: None,
        fresh: false,
        in_order: false,
        generic: false,
        record: false,
        assign: false,
        callees: vec![],
    };
    c.fields = derived::lost_fields(cx, &c);
    c.fields.retain(|f| !lost.contains(f));
    c
}

/// The view `c` is spread at `at` into an object whose type declares its object's `field`, which
/// the view's type lacks and nothing after the spread sets.
fn report_over(cx: &mut Ctx, c: &Copy, at: Span, field: &str) {
    let (from, to) = (cx.display(c.from), cx.display(c.to));
    cx.error(
        Diagnostic::error(
            format!("a value of type `{from}` is used as a `{to}`, and this program spreads it into an object with a field `{field}`: Node's spread would copy the object's `{field}` over that field"),
            c.span,
        )
        .with_label(at, "spread here, or in the function this calls")
        .with_note(format!("set `{field}` after the spread (`{{ ...x, {field}: … }}`) to give it its own value")),
    );
}

/// The view `c` is spread at `at` into an object literal of type `r`, and the program looks at
/// that object (`t` at `span`), which would show `lost`.
fn report_look(
    cx: &mut Ctx,
    c: &Copy,
    lost: &[String],
    (r, at): (TyId, Span),
    (t, span, how): (TyId, Span, Seen),
    in_keys: &[String],
) {
    let (from, to, into) = (cx.display(c.from), cx.display(c.to), cx.display(r));
    let (what, _) = look_words(cx, t, how, in_keys);
    let names: Vec<String> = (lost.iter())
        .map(|f| format!("`{}`", cx.shown_name(f)))
        .collect();
    cx.error(
        Diagnostic::error(
            format!("a value of type `{from}` is used as a `{to}`, it is spread into a `{into}`, and this program {what}: Node's spread copies all the object's fields, so that object would show {} too", names.join(", ")),
            c.span,
        )
        .with_label(at, "spread here")
        .with_label(span, "and looked at here, or in the function this calls")
        .with_note(format!("a spread takes the fields its source's type names: take the fields by name, or declare the parameter or variable as `{from}`")),
    );
}
