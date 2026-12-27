//! Does the program declare a property with only a getter (#6177)? A write of one through `any` is
//! refused with Node's `TypeError`, which a `catch` takes, or in `Reflect.set` with `false`.

use velt_syntax::ast;

use crate::body::FnCx;

/// The bit of `object_copies.trap_proxies` for the answer, over those of the traps
/// (`proxy_field_errors`).
pub(super) const GETTER_ONLY: u16 = 1 << 15;

impl FnCx<'_, '_> {
    /// Has a class or an object literal of the program's own code a getter without a setter of the
    /// same name?
    pub(super) fn program_getter_only(&mut self) -> bool {
        let has = self.program_facts(GETTER_ONLY) != 0;
        self.cx.write_refusals |= has;
        has
    }

    /// May a write through `any` be refused here: does the program freeze objects, or declare a key
    /// with only a getter?
    pub(super) fn may_refuse_writes(&mut self) -> bool {
        self.cx.write_refusals |= self.cx.freezes_objects();
        self.program_getter_only() || self.cx.write_refusals
    }

    /// [`Self::program_getter_only`], looked for once: [`GETTER_ONLY`] or 0.
    pub(super) fn find_getter_only(&self) -> u16 {
        let mut find = Find(false);
        for m in self.cx.modules.iter().filter(|m| !m.is_std) {
            velt_syntax::visit::walk_module(&m.ast, &mut find);
        }
        match find.0 {
            true => GETTER_ONLY,
            false => 0,
        }
    }
}

struct Find(bool);

impl Find {
    fn accessors<'a>(&mut self, all: impl Iterator<Item = (&'a str, bool)>) {
        let (getters, setters): (Vec<_>, Vec<_>) = all.partition(|a| a.1);
        self.0 |= getters.iter().any(|g| setters.iter().all(|s| s.0 != g.0));
    }
}

impl<'a> velt_syntax::visit::Visit<'a> for Find {
    fn item(&mut self, item: &'a ast::Item) {
        if let ast::ItemKind::Class(c) = &item.kind {
            let accessors = c.methods.iter().filter(|m| m.is_getter || m.is_setter);
            let accessors = accessors.filter(|m| !m.is_static);
            self.accessors(accessors.map(|m| (m.decl.sig.name.name.as_str(), m.is_getter)));
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        let ast::ExprKind::Object(props) = &e.kind else {
            return;
        };
        self.accessors(props.iter().filter_map(|p| {
            let ast::ObjectProp::KeyValue(k, v) = p else {
                return None;
            };
            let ast::ExprKind::Call { callee, .. } = &v.kind else {
                return None;
            };
            match &callee.kind {
                ast::ExprKind::Ident(f) if f.name == ast::OBJECT_GET_FN => Some((&*k.name, true)),
                ast::ExprKind::Ident(f) if f.name == ast::OBJECT_SET_FN => Some((&*k.name, false)),
                _ => None,
            }
        }));
    }
}

impl crate::ctx::Ctx<'_> {
    /// After the program's bodies: with one error type for all, a refusal leaves the function it is
    /// in, to a `catch` of any other.
    pub(crate) fn settle_refusals(&mut self) {
        let passes = self.ty.table.one_error.is_some() && self.refusal_and_catch == (true, true);
        self.write_refusals |= passes;
        self.refusals_caught |= passes;
    }
}
