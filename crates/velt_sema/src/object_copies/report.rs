//! The diagnostics of a conversion by copy the program could tell from the original
//! ([`super`]): a write to a copied field, and a look (print, `===`, keys, `in`, …) that shows
//! the copy.

use velt_common::{Diagnostic, Span};

use super::{Copy, Seen, Write};
use crate::ctx::Ctx;
use crate::hir::TyId;

pub(super) fn report_write(cx: &mut Ctx, c: &Copy, w: &Write) {
    cx.object_copies.left_out.note_refused(c);
    let (from, to) = (cx.display(c.from), cx.display(c.to));
    let (field, label) = if w.name.is_empty() {
        (
            "a field through `any`".to_string(),
            "a field is assigned here".to_string(),
        )
    } else {
        let name = cx.shown_name(&w.name);
        (
            format!("field `{name}`"),
            format!("`{name}` is assigned here"),
        )
    };
    // A copy an interface's getter makes of an object converted to it (`object_assigns.rs`)
    // has no place in the source: the write is the place, reported once (a part write goes
    // through the getter's copy and the setter's).
    const GETTER_COPY: &str = "an object converted to an interface holds";
    let reported = |cx: &Ctx| {
        cx.diags.iter().any(|d| {
            d.message.starts_with(GETTER_COPY) && d.labels.first().is_some_and(|l| l.span == w.span)
        })
    };
    if c.span == Span::DUMMY && reported(cx) {
        return;
    }
    let d = match c.span == Span::DUMMY {
        true => Diagnostic::error(
            format!(
                "{GETTER_COPY} a `{from}` that the interface reads as `{to}` by copying its fields, and this assigns {field} of that copy, which the object would not see"
            ),
            w.span,
        ),
        false => Diagnostic::error(
            format!(
                "a value of type `{from}` converts to `{to}` by copying its fields, and this program assigns {field}, which the other object would not see"
            ),
            c.span,
        )
        .with_label(w.span, label),
    };
    let d = match c.span == Span::DUMMY {
        true => d
            .with_note(format!("Node changes the object's own field; Velt's object types have fixed layouts, so each read of the field through the interface is a new `{to}` with the same field values"))
            .with_note(format!("give the object's field the interface's type (`{to}`), or assign the whole field through the interface")),
        false => with_notes(cx, d, c),
    };
    let d = cx.with_layout_note(d, c.to);
    cx.error(d);
}

pub(super) fn report_seen(
    cx: &mut Ctx,
    c: &Copy,
    t: TyId,
    span: Span,
    how: Seen,
    (in_keys, made): (&[String], Option<Span>),
) {
    let (what, why) = look_words(cx, t, how, in_keys);
    if c.literal {
        return report_literal(cx, c, what, span);
    }
    cx.object_copies.left_out.note_refused(c);
    let d = seen_text(cx, c, (what, why), span, made);
    cx.error(d);
}

/// That the program does `what` at `span`, which shows `c` by `why`.
pub(super) fn seen_text(
    cx: &mut Ctx,
    c: &Copy,
    (what, why): (String, &str),
    span: Span,
    made: Option<Span>,
) -> Diagnostic {
    let (from, to) = (cx.display(c.from), cx.display(c.to));
    let d = Diagnostic::error(
        format!("a value of type `{from}` converts to `{to}` by copying its fields, and this program {what}: {why}"),
        // A copy an interface's getter makes (`object_assigns.rs`) has no place of its own.
        if c.span == Span::DUMMY { span } else { c.span },
    )
    .with_label(span, "here, or in the function this calls");
    let d = match made {
        Some(at) => d.with_label(at, format!("the `{to}` is made a dynamic value here")),
        None => d,
    };
    let d = with_notes(cx, d, c);
    cx.with_layout_note(d, c.to)
}

/// An object literal that spreads fields its type has no place for (`Copy::literal`), where the
/// program `what`.
pub(super) fn report_literal(cx: &mut Ctx, c: &Copy, what: String, span: Span) {
    cx.object_copies.left_out.lost += 1;
    let to = cx.display(c.to);
    let lost: Vec<String> = (super::derived::lost_fields(cx, c).iter())
        .map(|f| match cx.key_spelling(f) {
            Some(k) => format!("`{k}`"),
            None => format!("`{f}`"),
        })
        .collect();
    let (fields, it) = match &lost[..] {
        [one] => (format!("field {one}"), "it"),
        _ => (format!("fields {}", lost.join(", ")), "them"),
    };
    let d = Diagnostic::error(
        format!(
            "this object literal is {} `{to}`, which has no {fields} that it spreads, and this program {what}: Node would find {it} there",
            article(&to)
        ),
        c.span,
    )
    .with_label(span, "here, or in the function this calls")
    .with_note(format!(
        "TypeScript allows this and keeps {it} in the object; Velt's object types have fixed layouts, so the `{to}` made here has only that type's fields"
    ))
    .with_note(format!(
        "to keep {it}, declare {it} in `{to}` as optional; to leave {it} out in Node too, write the fields `{to}` has instead of the spread, or take {it} out of what is spread (`const {{ field, ...rest }} = value`)"
    ));
    let d = cx.with_layout_note(d, c.to);
    cx.error(d);
}

/// How the look `how` at a `t` reads in a diagnostic, and why it shows a copy.
pub(super) fn look_words(
    cx: &mut Ctx,
    t: TyId,
    how: Seen,
    in_keys: &[String],
) -> (String, &'static str) {
    let shown = cx.display(t);
    let a = article(&shown);
    let what = match how {
        Seen::Printed => format!("prints {a} `{shown}`"),
        Seen::Serialized => format!("serializes {a} `{shown}`"),
        Seen::Keys => format!("lists the keys of {a} `{shown}`"),
        Seen::Identity => format!("compares `{shown}` values with `===` or `!==`"),
        Seen::Key => format!("uses `{shown}` values as keys compared by identity"),
        // Never reported itself (`sees`).
        Seen::FromDynamic => format!("converts a dynamic value to {a} `{shown}`"),
        Seen::Dynamic(_) => format!("converts {a} `{shown}` to a dynamic type"),
        Seen::Spread(_) => format!("spreads {a} `{shown}`"),
        Seen::In(i) => format!("tests {a} `{shown}` for key \"{}\"", in_keys[i as usize]),
        Seen::InAny => format!("tests {a} `{shown}` for a key known only at run time"),
        Seen::Read(i) => format!("reads \"{}\" of {a} `{shown}`", in_keys[i as usize]),
        Seen::ReadAny => format!("reads {a} `{shown}` at a key known only at run time"),
    };
    let why = match how {
        Seen::Identity => "two copies of one object are not `===`",
        Seen::Key => "two copies of one object are different keys",
        Seen::Spread(_) => "Node would copy all the original object's fields, in its order",
        Seen::In(_) | Seen::InAny => {
            "the copy lacks the original's other fields, which Node would find"
        }
        Seen::Read(_) | Seen::ReadAny => {
            "the copy lacks the original's other fields, whose values Node would read"
        }
        _ => "Node would show the original object's fields, in its order",
    };
    (what, why)
}

/// `an` before a vowel sound: `an any`, `an unknown`, `a User`.
fn article(shown: &str) -> &'static str {
    match shown.starts_with(['A', 'E', 'I', 'O', 'a', 'e', 'i', 'o']) || shown.starts_with("un") {
        true => "an",
        false => "a",
    }
}

pub(super) fn with_notes(cx: &mut Ctx, d: Diagnostic, c: &Copy) -> Diagnostic {
    let (from, to) = (cx.display(c.from), cx.display(c.to));
    let first = format!(
        "TypeScript allows this and passes the same object; Velt's object types have fixed layouts, so the `{to}` made from a `{from}` value is a new object with the same field values"
    );
    // A callable object's call (`callables::CALL_FIELD`) can't be written in an object literal.
    if c.fields
        .iter()
        .any(|f| crate::callables::is_hidden_field(f))
    {
        return d
            .with_note(first)
            .with_note(format!("declare the parameter or variable as `{from}`"));
    }
    let src = c.source.as_deref().unwrap_or("x");
    // A symbol key as written: `[KEY]: x[KEY]`.
    let fields: Vec<String> = (c.fields.iter())
        .map(|f| match cx.key_spelling(f) {
            Some(k) => format!("{k}: {src}{k}"),
            None => format!("{f}: {src}.{f}"),
        })
        .collect();
    let fields = match c.source {
        Some(_) => format!("`{{ {} }}`", fields.join(", ")),
        // An element of a converted array, or another value without a name.
        None => format!("`(x) => ({{ {} }})` with `.map`", fields.join(", ")),
    };
    d.with_note(first).with_note(format!(
        "build the new object explicitly, {fields} (a new object in TypeScript too), or declare the parameter or variable as `{from}`"
    ))
}
