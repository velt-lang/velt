//! Spreads and rests of a type a cast makes a view of another object (`Copies::view_casts`,
//! #5679). Such a spread reads the object's keys at run time (`FnCx::proxy_source`), of which the
//! literal takes those its source's type names. Node copies the others too, so the program is an
//! error where it shows a literal without them, as for a copy that left them out ([`derived`]):
//! a view of an object whose fields its type all names is spread as in Node.
//!
//! A spread in generic code doesn't read a view's keys yet (#4711): one of a type a cast makes a
//! view of is refused.

use velt_common::{Diagnostic, Span};

use super::derived::{self, derived_targets, SpreadInto};
use super::{look_words, related, Copy, Dynamic, Seen};
use crate::ctx::Ctx;
use crate::hir::TyId;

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

/// The program's spreads.
pub(super) struct Spreads<'a> {
    pub into: &'a [SpreadInto],
    /// Those in generic code, at their instantiations: the part's type and where it is written.
    pub generic: &'a [(TyId, Span)],
}

/// Report the spreads that would show a view's type (module docs).
pub(super) fn check(
    cx: &mut Ctx,
    mut casts: Vec<ViewCast>,
    spreads: &Spreads,
    (seen, in_keys): (&[(TyId, Span, Seen)], &[String]),
    looks: &Dynamic,
) {
    if casts.is_empty() || !seen.iter().any(|s| matches!(s.2, Seen::Spread(_))) {
        return;
    }
    lose_views_of_views(cx, &mut casts);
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
    let (mut into, _, over) = derived_targets(cx, &copies, spreads.into);
    // A literal of the view's own type (`{ ...v }`): the look at one may be at a view, whose object
    // shows its own fields, but types don't tell the two apart.
    for (c, into) in copies.iter().zip(&mut into) {
        for s in spreads.into {
            if related(cx, s.into, c.to) && derived::spreads(cx, s.part, c.to) {
                into.push((s.into, s.at));
            }
        }
    }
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
        &copies,
        &flagged,
        &into,
        (seen, in_keys),
        looks,
        &mut |cx, c, into, look| {
            let k = copies.iter().position(|d| std::ptr::eq(d, c));
            let lost = k.map(|k| lost[k].clone()).unwrap_or_default();
            report_look(cx, c, &lost, into, look, in_keys);
        },
    );
}

/// A view made of a view (`o as B` of an `o: A` that may be a view itself) leaves out what the
/// first one does too.
fn lose_views_of_views(cx: &mut Ctx, casts: &mut [ViewCast]) {
    loop {
        let mut changed = false;
        for i in 0..casts.len() {
            for j in 0..casts.len() {
                if i == j || casts[i].lost.is_none() || !related(cx, casts[i].from, casts[j].to) {
                    continue;
                }
                let Some(more) = casts[j].lost.clone() else {
                    casts[i].lost = None;
                    changed = true;
                    continue;
                };
                for f in more {
                    let has = cx.declared_presence(casts[i].to, &f);
                    let has = has.is_some_and(|p| p != crate::symbols::Presence::No);
                    let lost = casts[i].lost.get_or_insert_default();
                    if !has && !lost.contains(&f) {
                        lost.push(f);
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            return;
        }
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
