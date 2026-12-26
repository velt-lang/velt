//! What a class may do with `protected` members it inherits or promises: an override may make a
//! `protected` member public, but not a public one `protected`, nor a `protected` one `private`
//! (TypeScript's TS2415), and an interface's members are public (TS2420): neither a `protected` nor
//! a `private` one, the class's own or a base class's, stands in for them.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast::{Ident, TypeDecl};

use crate::ctx::Ctx;
use crate::defs::member_key;
use crate::hir::DefId;

/// Who may use a member, from anyone to the class only.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Access {
    Public,
    Protected,
    Private,
}

impl Access {
    fn of(private: bool, protected: bool) -> Access {
        match (private, protected) {
            (true, _) => Access::Private,
            (_, true) => Access::Protected,
            _ => Access::Public,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Access::Public => "public",
            Access::Protected => "protected",
            Access::Private => "private",
        }
    }
}

/// A member a class declares.
struct Declared<'a> {
    name: &'a Ident,
    is_static: bool,
    setter: bool,
    access: Access,
}

fn declared(t: &TypeDecl) -> impl Iterator<Item = Declared<'_>> {
    let fields = t.fields.iter().map(|f| Declared {
        name: &f.name,
        is_static: f.is_static,
        setter: false,
        access: Access::of(f.is_private, f.is_protected),
    });
    let methods = t.methods.iter().map(|m| Declared {
        name: &m.decl.sig.name,
        is_static: m.is_static,
        setter: m.is_setter,
        access: Access::of(m.is_private, m.is_protected),
    });
    (fields.chain(methods)).filter(|m| !m.name.is_private_name())
}

/// The access of `d`'s member `name` and the class declaring it, `d` or its nearest ancestor. Of
/// a getter and a setter, the one asked for if the class has it.
fn nearest(
    cx: &Ctx,
    d: DefId,
    name: &str,
    is_static: bool,
    setter: bool,
) -> Option<(Access, DefId)> {
    cx.nearest_class(d, |c, t| {
        let named = || declared(t).filter(|m| m.is_static == is_static && m.name.name == name);
        let found = (named().find(|m| m.setter == setter)).or_else(|| named().next())?;
        Some((found.access, c))
    })
}

/// The class, `d` or its nearest ancestor with a member `name`, that declares it `private`. Of a
/// getter and a setter, the one asked for if the class has it.
fn private(cx: &Ctx, d: DefId, name: &str, setter: bool) -> Option<DefId> {
    let field = cx.adt(d)?.fields.iter().find(|f| f.name == name);
    if let Some(f) = field {
        return f.private_to;
    }
    let mut cur = Some(d);
    for _ in 0..64 {
        let c = cur?;
        let method = |setter| {
            let m = cx.adt(c)?.methods.get(&member_key(name, setter));
            m.filter(|m| !m.is_static).map(|m| m.def)
        };
        if let Some(m) = method(setter).or_else(|| method(!setter)) {
            return cx.fn_info(m).is_private.then_some(c);
        }
        cur = super::classes::base_of_def(cx, c);
    }
    None
}

/// Reports what class `d` may not do (module docs).
pub(super) fn check(cx: &mut Ctx, d: DefId) {
    let Some(a) = cx.adt(d) else { return };
    let (Some(t), name) = (a.decl.get(), a.name.clone()) else {
        return;
    };
    let shown = |cx: &Ctx, d: DefId| cx.adt(d).map(|a| a.name.clone()).unwrap_or_default();
    let mut found: Vec<(Span, String, String)> = vec![];
    let protects = !cx.protected_names.is_empty();
    if let Some(base) = super::base_class(cx, d).filter(|_| protects) {
        for m in declared(t) {
            let base = nearest(cx, base, &m.name.name, m.is_static, m.setter);
            let Some((had, of)) = base.filter(|(had, _)| m.access > *had) else {
                continue;
            };
            if had != Access::Protected && m.access != Access::Protected {
                continue;
            }
            let (member, of) = (&m.name.name, shown(cx, of));
            found.push((
                m.name.span,
                format!(
                    "`{member}` is {} in `{name}` but {} in `{of}` (TypeScript's TS2415)",
                    m.access.word(),
                    had.word()
                ),
                format!(
                    "a `{name}` is used as a `{of}` too, where `{member}` is {}",
                    had.word()
                ),
            ));
        }
    }
    for b in &a.implements {
        let Some(i) = cx.iface(b.iface) else { continue };
        let fields = i.fields.iter().map(|f| (f.name.as_str(), false));
        let methods = (i.methods.iter()).map(|m| match m.name.strip_prefix("set ") {
            Some(n) => (n, true),
            None => (m.name.as_str(), false),
        });
        for (member, setter) in fields.chain(methods) {
            let near = match protects && cx.protected_names.contains(member) {
                true => nearest(cx, d, member, false, setter),
                false => private(cx, d, member, setter).map(|of| (Access::Private, of)),
            };
            let Some((access, of)) = near.filter(|(access, _)| *access != Access::Public) else {
                continue;
            };
            let (iface, access) = (&i.name, access.word());
            found.push((
                a.span,
                format!("`{name}` does not implement `{iface}`: `{member}` is {access} (TypeScript's TS2420)"),
                format!("the members of an interface are public; `{}` declares `{member}` as `{access}`", shown(cx, of)),
            ));
        }
    }
    found.sort_by_key(|(span, ..)| span.lo);
    found.dedup_by(|a, b| a.1 == b.1);
    for (span, what, note) in found {
        cx.error(Diagnostic::error(what, span).with_note(note));
    }
}
