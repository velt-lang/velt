//! Does the program name a `cause`? An `Error`'s `cause` may hold a value of any type, so what
//! std does for one it leaves out of a program that names none: there no code reads an error's
//! cause unless through an `any`.

use velt_syntax::ast::{self, Expr, ExprKind as E, ItemKind as I, Lit, ObjectProp as P};
use velt_syntax::ast::{Pattern, PatternKind, StmtKind as S, TypeExpr, TypeExprKind as T};
use velt_syntax::visit::{walk_module, Visit};

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};

/// The class of what few errors have, their `cause` among it (std/prelude/errors.velt).
const EXTRAS: &str = "ErrorExtras";
const CAUSE: &str = "cause";

/// Is class `d` what holds an error's `cause`?
pub(crate) fn holds_cause(cx: &Ctx, d: DefId) -> bool {
    cx.adt(d).is_some_and(|a| a.name == EXTRAS) && cx.declared_in_std(d)
}

/// Is `m` the prelude `Error`'s getter or setter of `cause`?
pub(crate) fn is_accessor(cx: &Ctx, owner: DefId, m: DefId) -> bool {
    let key =
        |k: &str| (cx.adt(owner)).is_some_and(|a| a.methods.get(k).is_some_and(|r| r.def == m));
    Some(owner) == cx.prelude_adt("Error") && (key(CAUSE) || key("set cause"))
}

/// The types of the fields of `d` that values of it make live: but a `cause`'s `unknown`
/// (`ErrorOptions`, which an error may hold and its constructor takes). A value there comes from code that
/// converts it, which makes `unknown` live itself.
pub(crate) fn field_types(cx: &Ctx, d: DefId) -> Vec<TyId> {
    let fields = cx.adt(d).map_or(&[][..], |a| &a.fields[..]);
    let held = |f: &&crate::defs::FieldInfo| f.name != CAUSE || cx.dynamic(f.ty).is_none();
    fields.iter().filter(held).map(|f| f.ty).collect()
}

/// Does code or a type of the program name a `cause`: a property or a member, or the text?
pub(crate) fn names_cause(cx: &Ctx) -> bool {
    let mut own = cx.modules.iter().filter(|m| !m.is_std);
    own.any(|m| {
        let mut v = Named(false);
        walk_module(&m.ast, &mut v);
        v.0
    })
}

struct Named(bool);

impl Named {
    fn name(&mut self, n: &ast::Ident) {
        self.0 |= n.name == CAUSE;
    }

    fn pattern(&mut self, p: Option<&Pattern>) {
        match p.map(|p| &p.kind) {
            Some(PatternKind::Object { fields, .. }) => fields.iter().for_each(|(k, p)| {
                self.name(k);
                self.pattern(Some(p));
            }),
            Some(PatternKind::Array { elems, .. }) => {
                elems.iter().for_each(|p| self.pattern(Some(p)));
            }
            Some(PatternKind::Default { pattern, .. }) => self.pattern(Some(pattern)),
            _ => {}
        }
    }

    fn sig(&mut self, s: &ast::FnSig) {
        self.name(&s.name);
        for p in &s.params {
            // A constructor's may be a property too.
            self.name(&p.name);
            self.pattern(p.pattern.as_ref());
        }
    }
}

impl<'a> Visit<'a> for Named {
    fn item(&mut self, i: &'a ast::Item) {
        match &i.kind {
            I::Class(t) | I::Struct(t) => {
                t.fields.iter().for_each(|f| self.name(&f.name));
                t.methods.iter().for_each(|m| self.sig(&m.decl.sig));
            }
            I::Interface(i) => {
                i.fields.iter().for_each(|f| self.name(&f.name));
                i.methods.iter().for_each(|m| self.sig(&m.sig));
            }
            _ => {}
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, _: &'a ast::Block) {
        self.sig(sig);
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            S::ForOf { pattern, .. } => self.pattern(Some(pattern)),
            S::Try { catch, .. } => {
                self.pattern(catch.as_ref().and_then(|(p, _)| p.as_ref()));
            }
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        self.pattern(Some(&v.pattern));
    }

    fn expr(&mut self, e: &'a Expr) {
        match &e.kind {
            E::Member { prop, .. } => self.name(prop),
            E::Lit(Lit::Str(s)) => self.0 |= s == CAUSE,
            E::Object(props) => props.iter().for_each(|p| match p {
                P::KeyValue(k, _) | P::Shorthand(k) => self.name(k),
                P::Method(f) => self.sig(&f.sig),
                P::Spread(_) => {}
            }),
            E::Arrow { params, .. } => {
                params.iter().for_each(|p| self.pattern(p.pattern.as_ref()));
            }
            _ => {}
        }
    }

    fn ty(&mut self, t: &'a TypeExpr) {
        match &t.kind {
            T::Object(fields) | T::IndexSig { fields, .. } => {
                fields.iter().for_each(|f| self.name(&f.name));
            }
            T::Literal(l) => self.0 |= matches!(&l.lit, Lit::Str(s) if s == CAUSE),
            _ => {}
        }
    }
}
