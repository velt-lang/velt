//! A copy that is copied again, to a type with a field the first left out (#7055): `A { a?, b? }` given
//! as a `B { b? }`, which is given as a `C { b?, a? }`. Node hands on the one object, and `c.a` is there;
//! the second copy finds no `a` in what it copies. Nothing else shows it: the field is optional in `C`,
//! so it reads as `undefined`.
//!
//! An error only where the program uses such a field: it reads it, or looks at a whole value that may hold
//! a `C`. What it is asked of is the types: an object that never had the field is refused with the others.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use super::{derived, one_type, with_notes, Copy, Dynamic, Seen};
use crate::ctx::Ctx;
use crate::hir::{Expr, ExprKind as E, Pat, PatKind, TyId, TyKind};

/// Where a copy's field is missed: the field, the later copy's place and its type.
struct Missed {
    field: String,
    at: Span,
    to: TyId,
    /// The types that have what became of the field: `to`, and those it is copied to in turn.
    held: Vec<TyId>,
}

/// Reports the copies some of whose fields a later one misses. `views`: the conversions that are views of
/// the one object by now, by place and type; `flagged`: those reported already.
pub(super) fn check(
    cx: &mut Ctx,
    copies: &[Copy],
    (views, flagged): (&FxHashSet<(Span, TyId)>, &mut [bool]),
    looks: &Dynamic,
) {
    // Few conversions leave an optional field absent that their source lacks.
    let later: FxHashSet<&String> = (copies.iter().filter(|c| !c.record))
        .flat_map(|c| &c.absent)
        .collect();
    if later.is_empty() {
        return;
    }
    let mut missed = vec![];
    for (i, c) in copies.iter().enumerate() {
        if c.record || c.literal || flagged[i] {
            continue;
        }
        for field in derived::lost_fields(cx, c) {
            if later.contains(&field) {
                let found = missed_at(cx, copies, (i, &field), views);
                missed.extend(found.map(|m| (i, m)));
            }
        }
    }
    if missed.is_empty() {
        return;
    }
    let names: FxHashSet<&str> = missed.iter().map(|m| m.1.field.as_str()).collect();
    let reads = reads_of(cx, &names, copies);
    for (i, m) in &missed {
        if !flagged[*i] && used(cx, m, &reads, looks) {
            flagged[*i] = true;
            report(cx, &copies[*i], m);
        }
    }
}

/// The first conversion that misses `field` of copy `i`, whatever its values went through.
fn missed_at(
    cx: &mut Ctx,
    copies: &[Copy],
    (i, field): (usize, &str),
    views: &FxHashSet<(Span, TyId)>,
) -> Option<Missed> {
    let is_view = |c: &Copy| views.contains(&(c.span, c.to));
    // Each type a value has on the way, and whether it is a view of the object still.
    let mut on_way = vec![(copies[i].to, is_view(&copies[i]))];
    let mut next = 0;
    while let Some(&(t, viewed)) = on_way.get(next) {
        next += 1;
        for c in copies.iter().filter(|c| !c.record) {
            let viewed = viewed && is_view(c);
            if !gives(cx, t, c) {
                continue;
            }
            if !viewed && c.absent.iter().any(|f| f == field) {
                let held = holders(cx, copies, c.to, field);
                let (field, at, to) = (field.to_string(), c.span, c.to);
                return Some(Missed {
                    field,
                    at,
                    to,
                    held,
                });
            }
            if !c.fields.iter().any(|f| f == field) && !on_way.contains(&(c.to, viewed)) {
                on_way.push((c.to, viewed));
            }
        }
    }
    None
}

/// Is a value of type `t` what `c` copies?
fn gives(cx: &mut Ctx, t: TyId, c: &Copy) -> bool {
    c.from == t || one_type(cx, c.from, t, None)
}

/// `t`, and the types its `field` is copied to.
fn holders(cx: &mut Ctx, copies: &[Copy], t: TyId, field: &str) -> Vec<TyId> {
    let mut held = vec![t];
    let mut next = 0;
    while let Some(&t) = held.get(next) {
        next += 1;
        for c in copies {
            if c.fields.iter().any(|f| f == field) && !held.contains(&c.to) && gives(cx, t, c) {
                held.push(c.to);
            }
        }
    }
    held
}

/// Does the program read the field of one of the types that hold it, or look at a whole value of one?
fn used(cx: &mut Ctx, m: &Missed, reads: &[(String, TyId)], looks: &Dynamic) -> bool {
    m.held.iter().any(|&h| {
        (reads.iter().filter(|r| r.0 == m.field))
            .any(|r| cx.has_type_params(r.1) || r.1 == h || one_type(cx, r.1, h, None))
            || looks.seen.iter().any(|&(t, _, how)| {
                let whole = !matches!(
                    how,
                    Seen::Identity | Seen::Key | Seen::FromDynamic | Seen::In(_) | Seen::Read(_)
                );
                whole && looks.holds(cx, t, h)
            })
    })
}

/// The reads of a field of one of `names`, with the type it is read of: not what is only written, nor what
/// a conversion reads to copy it.
fn reads_of(cx: &Ctx, names: &FxHashSet<&str>, copies: &[Copy]) -> Vec<(String, TyId)> {
    struct Reads<'a, 'm> {
        cx: &'a Ctx<'m>,
        names: &'a FxHashSet<&'a str>,
        copied: FxHashSet<(Span, TyId)>,
        written: FxHashSet<*const Expr>,
        out: Vec<(String, TyId)>,
    }
    impl Reads<'_, '_> {
        fn note(&mut self, t: TyId, index: u32) {
            let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
                return;
            };
            let field = (self.cx.adt(*d)).and_then(|a| a.fields.get(index as usize));
            let read = field.filter(|f| self.names.contains(f.name.as_str()));
            if let Some(f) = read {
                let read = (f.name.clone(), t);
                if !self.out.contains(&read) {
                    self.out.push(read);
                }
            }
        }
    }
    impl crate::visit_ref::Visit for Reads<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            match &e.kind {
                E::Assign { place, .. } => {
                    self.written.insert(&**place as *const Expr);
                }
                E::Field { base, index, .. }
                    if !self.written.contains(&(e as *const Expr))
                        && !self.copied.contains(&(e.span, base.ty)) =>
                {
                    self.note(base.ty, *index);
                }
                _ => {}
            }
        }
        fn pat(&mut self, p: &Pat) {
            if let PatKind::Adt { fields } = &p.kind {
                fields.iter().for_each(|(i, _)| self.note(p.ty, *i));
            }
        }
    }
    let mut reads = Reads {
        cx,
        names,
        copied: copies.iter().map(|c| (c.span, c.from)).collect(),
        written: FxHashSet::default(),
        out: vec![],
    };
    for i in 0..cx.defs.len() {
        match cx.defs.get(i).and_then(|d| d.as_ref()) {
            Some(crate::hir::Def::Fn(f)) => {
                crate::visit_ref::block(&f.body.block, &mut reads);
            }
            _ => {
                for init in crate::inst_sites::inits_of(&cx.info[i]) {
                    crate::visit_ref::expr(init, &mut reads);
                }
            }
        }
    }
    reads.out
}

fn report(cx: &mut Ctx, c: &Copy, m: &Missed) {
    cx.object_copies.left_out.note_refused(c);
    let (from, to, last) = (cx.display(c.from), cx.display(c.to), cx.display(m.to));
    let field = cx.shown_name(&m.field).to_string();
    let at = if c.span == Span::DUMMY { m.at } else { c.span };
    let d = Diagnostic::error(
        format!(
            "a value of type `{from}` converts to `{to}` by copying its fields, which leaves out `{field}`, and this program converts a `{to}` to `{last}` and uses its `{field}`: Node would find it there"
        ),
        at,
    )
    .with_label(m.at, format!("`{field}` would be `undefined` here"));
    let d = with_notes(cx, d, c).with_note(format!(
        "or declare `{field}` in `{to}` as optional, so that the copy keeps it"
    ));
    let d = cx.with_layout_note(d, c.to);
    cx.error(d);
}
