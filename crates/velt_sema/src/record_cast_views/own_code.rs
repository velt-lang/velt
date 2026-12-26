//! May an object's own code tell a copy of it, or change it, though nothing else has the object
//! ([`super::unseen_objects`])? An arrow function in a field keeps `this`, a getter reads another
//! field each time, a setter writes one, `toString` runs where a text is made of it. A copy has
//! what the fields held as it was made, and calls such code on the object.
//!
//! One rule for all of them, on the careful side: the object's class must be one of the program's,
//! as its bases must, with
//! - no accessor, and no method that `T` names, that is reached through an `any`, or that runs
//!   without being named ([`UNSAID`]);
//! - field initializers that use `this` only to read a plain field;
//! - no field whose object the copy would copy as well, but for a literal of plain values that no
//!   constructor of the class replaces.
//!
//! What a constructor does with `this` is `fresh_functions`' to say.

use super::unseen_objects::Query;
use crate::defs::{is_setter_key, key_member_name, FieldInfo};
use crate::hir::{Callee, Conversion, Def, DefId, Expr, ExprKind as E, LocalId, TyId};
use crate::visit_ref as visit;

/// What runs of an object without its name in the program. Every symbol's counts as well.
const UNSAID: [&str; 4] = ["toString", "toJSON", "valueOf", "then"];

impl Query<'_, '_> {
    /// Does the code of class `d` leave its objects alone, where one is copied as `to` (`None`: not
    /// known)?
    pub(super) fn leaves_alone(&mut self, d: DefId, to: Option<TyId>) -> bool {
        let names = to.map(|t| self.cx.view_fields(t).unwrap_or_default());
        let mut class = Some(d);
        while let Some(d) = class {
            let Some(a) = self.cx.adt(d) else {
                return false;
            };
            if self.cx.modules[a.module].is_std {
                return false;
            }
            let methods = a.methods.iter().filter(|(_, m)| !m.is_static);
            for (key, m) in methods {
                let name = key_member_name(key);
                let named = |n: &str| self.objects.any_names.contains(&Some(n.to_string()));
                let called = names.as_ref().is_none_or(|f| f.iter().any(|f| f.0 == name))
                    || self.objects.any_names.contains(&None)
                    || named(name)
                    || UNSAID.contains(&name)
                    || name.starts_with('[');
                if called || is_setter_key(key) || self.cx.fn_info(m.def).is_getter {
                    return false;
                }
            }
            let inits = (a.fields.iter().filter_map(|f| f.default.as_ref()))
                .chain(a.redefined.iter().filter_map(|r| r.init.as_ref()));
            if !inits.clone().all(|x| self.keeps_this(x)) {
                return false;
            }
            let made = |f: &FieldInfo| {
                a.own_ctor.is_none() && f.default.as_ref().is_some_and(|x| self.plain_literal(x))
            };
            let held: Vec<_> = (a.fields.iter().filter(|f| !made(f)))
                .map(|f| (f.name.clone(), f.ty))
                .collect();
            class = a.base.and_then(|b| Some(self.cx.class_of(b)?.0));
            if (held.into_iter()).any(|(name, t)| self.copied_as(t, &name, to).is_some()) {
                return false;
            }
        }
        true
    }

    /// Is `e` a literal that holds plain values and such literals alone?
    fn plain_literal(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Lit(_) => true,
            E::ToDyn { expr: x, .. } | E::WrapSome(x) | E::Upcast(x) => self.plain_literal(x),
            E::AdtLit {
                converted: Conversion::No,
                spread: None,
                fields: xs,
                ..
            }
            | E::ArrayLit(xs)
            | E::Tuple(xs) => xs.iter().all(|x| self.plain_literal(x)),
            _ => false,
        }
    }

    /// Does the field initializer `init` use `this` for nothing but to read a plain field? One that
    /// uses it is a function of its own, called with it.
    fn keeps_this(&self, init: &Expr) -> bool {
        let of = |c: DefId| match self.cx.defs.get(c.0 as usize) {
            Some(Some(Def::Fn(f))) => Some(f),
            _ => None,
        };
        // How often a variable is named, and how often to read a plain field of it.
        let (mut uses, mut reads) = (0, 0);
        let mut look = |e: &Expr| match &e.kind {
            E::Local(l, _) if *l == LocalId(0) => uses += 1,
            E::Field { base, .. }
                if matches!(base.kind, E::Local(LocalId(0), _)) && self.cx.plain_value(e.ty) =>
            {
                reads += 1;
            }
            E::Closure(c) => {
                uses += usize::from(of(*c).is_none_or(|f| !f.captures.is_empty()));
            }
            _ => {}
        };
        match &init.kind {
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } if matches!(
                args[..],
                [Expr {
                    kind: E::Local(..),
                    ..
                }]
            ) =>
            {
                match of(*d) {
                    Some(f) => visit::exprs(&f.body.block, &mut look),
                    None => return false,
                }
            }
            _ => visit::exprs_in(init, &mut look),
        }
        uses == reads
    }
}
