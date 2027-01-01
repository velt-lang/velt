//! The methods of `Object.prototype` called on an `any` (#6581): `o.hasOwnProperty(k)`,
//! `o.propertyIsEnumerable(k)`, and `o.toString()` in a program with a `[Symbol.toStringTag]`. The
//! object's call slot answers them after its own members (`velt_vir` `any_object_proto.rs`), with
//! std's functions, which are loaded for a program that has such a call.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};
use velt_syntax::visit::{self, Visit};

use super::setters::synth;
use crate::any::Dynamic;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir;
use crate::hook_calls::{self as hooks, ty, HookTy};

const TAG: &str = "[Symbol.toStringTag]";

impl FnCx<'_, '_> {
    /// Notes the call `recv.name(args)`, before it is checked: one the program writes, or that of a view
    /// converted to a string.
    pub(super) fn note_object_method(&mut self, recv: &hir::Expr, name: &str, args: &[ast::Expr]) {
        use velt_common::std_hooks::hook_index;
        // First what is told at once: `toString` is called on every kind of value, in std's code too.
        if !matches!(name, "hasOwnProperty" | "propertyIsEnumerable" | "toString")
            || self.cx.dynamic(recv.ty) != Some(Dynamic::Any)
            || self.cx.scopes[self.module].is_std
        {
            return;
        }
        let text = matches!(
            args.first().map(|a| &a.kind),
            Some(E::Lit(ast::Lit::Str(_)))
        );
        let hook = match name {
            "hasOwnProperty" if text => hook_index::any_own_has_named,
            "hasOwnProperty" => hook_index::any_own_has,
            "propertyIsEnumerable" => hook_index::any_own_listed,
            "toString" if self.cx.writes_string_tag() => hook_index::any_tag_text,
            _ => return,
        };
        self.note_dyn_members();
        self.cx
            .demand_std(velt_common::std_module!(lang_hooks_any_own));
        // Lowering's to call: a build by units has it live only when told.
        crate::body::lazy_std::ask_hook(self.cx, hook);
    }

    /// `Object.hasOwn(o, k)` of an `any` `o` and a symbol `k`. A symbol constant names the member it keys
    /// (`name`), as in `KEY in o`; one known only when the program runs has none (`""`). A proxy's trap
    /// sees the symbol itself.
    pub(super) fn any_has_own_symbol(
        &mut self,
        (o, k): (&ast::Expr, &ast::Expr),
        name: String,
        span: Span,
    ) -> hir::Expr {
        let name = synth(ast::ExprKind::Lit(ast::Lit::Str(name)), k.span);
        let (o, k) = (ty::Any::of(o.clone()), ty::Symbol::of(k.clone()));
        let name = ty::Str::of(name);
        self.demand_any_sym();
        let call = match self.uses_proxy() {
            true => hooks::any_has_own_sym(o, name, k),
            false => hooks::any_has_own_sym_plain(o, name, k),
        };
        call.check(self, span)
    }
}

impl Ctx<'_> {
    /// Has a class, or an object literal, of the program a `[Symbol.toStringTag]`, or may its code
    /// write one to an object (it names the symbol: `o[Symbol.toStringTag] = "Tag"`,
    /// `Object.defineProperty(o, Symbol.toStringTag, …)`)? Each module is looked
    /// through once a round, also one that generated code adds after the first question.
    pub(crate) fn writes_string_tag(&self) -> bool {
        let (looked, tagged) = self.tag_written.get();
        if tagged || looked == self.modules.len() {
            return tagged;
        }
        let mut found = Tagged(false);
        for m in self.modules[looked..].iter().filter(|m| !m.is_std) {
            crate::check_work::add_tag_walk();
            visit::walk_module(&m.ast, &mut found);
        }
        self.tag_written.set((self.modules.len(), found.0));
        found.0
    }

    /// Does the program's own code call a method of one of the names answered with std's functions?
    pub(crate) fn calls_object_method(&self) -> bool {
        let mut found = Called(false);
        for m in self.modules.iter().filter(|m| !m.is_std) {
            visit::walk_module(&m.ast, &mut found);
        }
        found.0
    }
}

/// Finds a call of such a method.
struct Called(bool);

impl<'a> Visit<'a> for Called {
    fn expr(&mut self, e: &'a ast::Expr) {
        let E::Call { callee, .. } = &e.kind else {
            return;
        };
        if let E::Member { prop, .. } = &callee.kind {
            self.0 |= ["hasOwnProperty", "propertyIsEnumerable", "toString"]
                .contains(&prop.name.as_str());
        }
    }
}

/// Finds a `[Symbol.toStringTag]` member, or the symbol named in an expression.
struct Tagged(bool);

impl<'a> Visit<'a> for Tagged {
    fn item(&mut self, item: &'a ast::Item) {
        if let ast::ItemKind::Class(c) | ast::ItemKind::Struct(c) = &item.kind {
            self.0 |= c.fields.iter().any(|f| f.name.name == TAG)
                || c.methods.iter().any(|m| m.decl.sig.name.name == TAG);
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        self.0 |= match &e.kind {
            // The symbol itself, or a key: the parser names `o[Symbol.toStringTag]` as a member.
            E::Member { prop, .. } => prop.name == "toStringTag" || prop.name == TAG,
            E::Object(props) => props.iter().any(|p| match p {
                ast::ObjectProp::KeyValue(k, _) | ast::ObjectProp::Shorthand(k) => k.name == TAG,
                ast::ObjectProp::Method(m) => m.sig.name.name == TAG,
                ast::ObjectProp::Spread(_) => false,
            }),
            _ => false,
        };
    }
}
