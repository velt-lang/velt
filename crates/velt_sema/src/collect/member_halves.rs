//! A class's fields and accessors beside an interface's default accessors of the same name (#7232).
//! In JavaScript a property is one member: a field, or a getter with its setter. So a field, the
//! class's own or a base class's, is the property ([`field_wins`]), also where a base class got the
//! default ([`hides_default`]), and where a class has a getter or a setter alone, a default of the
//! other half isn't mixed in: such a class doesn't implement the interface ([`check`]).

use velt_common::{Diagnostic, Span};

use super::abstracts::inherited;
use super::classes::{base_of_def, has_default};
use crate::ctx::Ctx;
use crate::defs::{is_setter_key, key_member_name, member_key, AdtInfo, IfaceMethod, MethodRef};
use crate::hir::DefId;

fn is_accessor(m: &IfaceMethod) -> bool {
    m.is_getter || is_setter_key(&m.name)
}

/// Is `m`, an accessor of an interface, a field of class `a`?
pub(super) fn field_wins(a: &AdtInfo, m: &IfaceMethod) -> bool {
    is_accessor(m) && (a.fields.iter()).any(|f| f.name == key_member_name(&m.name))
}

/// Does field `index` of class `d` take the place of `key`, which an interface gives as a default: an
/// accessor or a method a base class of `d` got so, or a method `d` itself would get? (An accessor
/// `d` would get isn't one of its members where it has the field: [`field_wins`].)
pub(super) fn hides_default(cx: &Ctx, d: DefId, index: usize, key: &str) -> bool {
    let own = cx.adt(d).is_some_and(|a| index >= a.own_fields_start);
    let mut cur = Some(d);
    for _ in 0..64 {
        let Some(c) = cur else { break };
        if written(cx, c, key) {
            return false;
        }
        // An accessor `d` itself would get may be one a base class got too.
        if let Some(m) = default_of(cx, c, key).filter(|m| c != d || !is_accessor(m)) {
            return m.generics.len() == 0 && (own || c == d);
        }
        if !own {
            // One it inherits is a base class's to look at.
            return false;
        }
        cur = base_of_def(cx, c);
    }
    false
}

/// Has class `c` a method or an accessor `key` of its own, other than one the compiler gave it for a
/// default?
fn written(cx: &Ctx, c: DefId, key: &str) -> bool {
    let Some(a) = cx.adt(c) else { return false };
    if !a.methods.get(key).is_some_and(|m| !m.is_static) {
        return false;
    }
    let Some(decl) = a.decl.get() else {
        return !has_default(cx, c, key);
    };
    let named = |m: &velt_syntax::ast::Method| {
        cx.method_key(a.module, &m.decl.sig.name, m.is_setter) == key
    };
    decl.methods.iter().any(|m| !m.is_static && named(m))
}

/// The default `key` of an interface class `c` implements.
fn default_of<'c>(cx: &'c Ctx, c: DefId, key: &str) -> Option<&'c IfaceMethod> {
    (cx.adt(c)?.implements.iter())
        .filter_map(|b| cx.iface(b.iface))
        .flat_map(|i| &i.methods)
        .find(|m| m.name == key && m.default.is_some())
}

/// Half an accessor pair a class has alone, beside an interface's default of the other half.
struct Half {
    iface: DefId,
    /// The key of the half the class lacks.
    lacks: String,
}

/// The halves class `d` has, by itself or from its base classes, whose other half only a default of
/// an interface of theirs would give.
fn halves(cx: &Ctx, d: DefId) -> Vec<Half> {
    let mut out: Vec<Half> = vec![];
    let mut cur = Some(d);
    for _ in 0..64 {
        let Some(c) = cur else { break };
        for b in cx.adt(c).map_or(&[][..], |a| &a.implements) {
            let Some(i) = cx.iface(b.iface) else { continue };
            for m in &i.methods {
                if m.default.is_none() || !is_accessor(m) || out.iter().any(|h| h.lacks == m.name) {
                    continue;
                }
                let other = member_key(key_member_name(&m.name), !is_setter_key(&m.name));
                let field = cx.adt(d).is_some_and(|a| field_wins(a, m));
                if !field && !declares(cx, d, &m.name) && declares(cx, d, &other) {
                    out.push(Half {
                        iface: b.iface,
                        lacks: m.name.clone(),
                    });
                }
            }
        }
        cur = base_of_def(cx, c);
    }
    out
}

/// Has class `d` the accessor `key`, its own or a base class's?
fn declares(cx: &Ctx, d: DefId, key: &str) -> bool {
    let own = cx.adt(d).and_then(|a| a.methods.get(key));
    match own.filter(|m| !m.is_static) {
        Some(m) => cx.fn_info(m.def).is_getter || is_setter_key(key),
        None => {
            inherited(cx, d, key).is_some_and(|m| cx.fn_info(m).is_getter || is_setter_key(key))
        }
    }
}

/// Reports each class of `adts` with half an accessor pair, where its base class hasn't the same.
/// Asked before the compiler gives classes methods of its own for the defaults they take.
pub(super) fn check(cx: &mut Ctx, adts: &[DefId]) {
    let mut found: Vec<(Span, String, String)> = vec![];
    for &d in adts {
        // A class that declares no accessor and implements nothing has the halves of its base class.
        let new = cx.adt(d).is_some_and(|a| {
            let accessor =
                |(k, m): (&String, &MethodRef)| is_setter_key(k) || cx.fn_info(m.def).is_getter;
            !a.implements.is_empty() || a.methods.iter().any(accessor)
        });
        if !new {
            continue;
        }
        let had = |h: &Half| {
            base_of_def(cx, d).is_some_and(|b| halves(cx, b).iter().any(|o| o.lacks == h.lacks))
        };
        for h in halves(cx, d).into_iter().filter(|h| !had(h)) {
            let (Some(a), Some(i)) = (cx.adt(d), cx.iface(h.iface)) else {
                continue;
            };
            let (class, iface, name) = (&a.name, &i.name, key_member_name(&h.lacks));
            let (has, lacks, write) = match is_setter_key(&h.lacks) {
                true => ("getter", "setter", format!("set {name}(value)")),
                false => ("setter", "getter", format!("get {name}()")),
            };
            found.push((
                a.span,
                format!("`{class}` does not implement `{iface}`: its `{name}` has a {has} and no {lacks}"),
                format!("a getter and its setter are one property, so the default {lacks} of `{iface}` isn't added to the {has} of `{class}`: write `{write}` too"),
            ));
        }
    }
    for (span, what, note) in found {
        cx.error(Diagnostic::error(what, span).with_note(note));
    }
}
