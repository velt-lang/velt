//! `protected` members, read from the declarations: which class's `protected` one a member of a
//! class is. A program without any (`Ctx::protected_names`) asks nothing.

use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::hir::DefId;

impl Ctx<'_> {
    /// Class `d` or its nearest ancestor for which `of` gives something.
    pub(crate) fn nearest_class<T>(
        &self,
        d: DefId,
        of: impl Fn(DefId, &ast::TypeDecl) -> Option<T>,
    ) -> Option<T> {
        let mut cur = Some(d);
        // A class that extends itself is reported elsewhere.
        for _ in 0..64 {
            let c = cur?;
            let a = self.adt(c)?;
            if let Some(found) = a.decl.get().and_then(|t| of(c, t)) {
                return Some(found);
            }
            cur = a.base.and_then(|b| self.class_of(b)).map(|(b, _)| b);
        }
        None
    }

    /// The class declaring field `name` of the instances of class `d`, when it is `protected`. A
    /// subclass may declare the field again as public.
    pub(crate) fn protected_field(&self, d: DefId, name: &str) -> Option<DefId> {
        if !self.protected_names.contains(name) {
            return None;
        }
        // A member named by a symbol has a key of its own (`Ctx::member_key`): found by its place.
        let mut fields = self.adt(d)?.fields.iter();
        let place = fields.find(|f| f.name == name).map(|f| f.span);
        self.nearest_class(d, |c, t| {
            let mut own = t.fields.iter().filter(|f| !f.is_static);
            own.find(|f| f.name.name == name || Some(f.name.span) == place)
                .map(|f| f.is_protected.then_some(c))
        })
        .flatten()
    }

    /// The class declaring method or accessor `def`, when it is `protected`.
    pub(crate) fn protected_fn(&self, def: DefId) -> Option<DefId> {
        if self.protected_names.is_empty() {
            return None;
        }
        let f = self.fn_info(def);
        let owner = f.owner?;
        let decl = self.adt(owner)?.decl.get()?;
        let mut own = decl.methods.iter();
        own.find(|m| m.decl.sig.name.span == f.name_span)
            .filter(|m| m.is_protected)
            .map(|_| owner)
    }

    /// Is the static field `name` that class `d` declares `protected`?
    pub(crate) fn protected_static(&self, d: DefId, name: &str) -> bool {
        self.protected_names.contains(name)
            && self.adt(d).and_then(|a| a.decl.get()).is_some_and(|t| {
                (t.fields.iter()).any(|f| f.is_static && f.is_protected && f.name.name == name)
            })
    }
}
