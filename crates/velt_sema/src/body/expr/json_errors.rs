//! What a class's `toJSON` throws, `JSON.stringify` throws (std/lang/hooks/json_fault.velt), as a
//! fault that a `catch` of the function calling it takes (`std_hooks::text_faults`). The function
//! throws it too, so that a caller's `catch` takes it as in JavaScript (#6534): it counts as what a
//! proxy's trap throws (`proxy_field_errors.rs`), under the same conditions, so that it is never a
//! compile error (`throws::proxy_fields`).
//!
//! So does what a `toJSON` throws that an object has as a member of its own (#5873), as `any`: the
//! object may come from anywhere, so which function it is isn't known. Counted in a program whose
//! code gives an object such a member that may throw ([`OwnJson`]).

use velt_common::Span;
use velt_syntax::{ast, visit};

use crate::body::FnCx;
use crate::defs::{DefInfo, FnSource, ThrowSrc};
use crate::hir::{AdtKind, DefId, TyId, TyKind};
use crate::hooks::TO_JSON;
use crate::object_copies::holds_by;

/// May the body throw, by what is written: a `throw`, a call, a `new`?
#[derive(Default)]
struct MayThrow(bool);

impl<'a> visit::Visit<'a> for MayThrow {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        self.0 |= matches!(s.kind, ast::StmtKind::Throw(..));
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        self.0 |= matches!(
            e.kind,
            ast::ExprKind::Call { .. } | ast::ExprKind::New { .. }
        );
    }
}

/// The bit of `object_copies.trap_proxies` for [`FnCx::find_own_json`]'s answer, over those of
/// the traps (`proxy_field_errors`).
const OWN_JSON_THROWS: u16 = 1 << 14;

/// Does the code give an object a member `toJSON` of its own that may throw: in an object
/// literal, as a class's field, by an assignment, or under the text `"toJSON"`?
#[derive(Default)]
struct OwnJson(bool);

impl OwnJson {
    /// `toJSON` is `value`: what a function written there may throw, by [`MayThrow`]. Any other
    /// value but a literal may be a function from elsewhere.
    fn value(&mut self, value: &ast::Expr) {
        self.0 |= match &value.kind {
            ast::ExprKind::Lit(_) => false,
            ast::ExprKind::Paren(x) => return self.value(x),
            ast::ExprKind::Arrow { .. } | ast::ExprKind::Function(_) => {
                let mut may = MayThrow::default();
                visit::walk_expr(value, &mut may);
                may.0
            }
            _ => true,
        };
    }
}

impl<'a> visit::Visit<'a> for OwnJson {
    fn item(&mut self, item: &'a ast::Item) {
        if let ast::ItemKind::Class(c) = &item.kind {
            for f in c.fields.iter().filter(|f| f.name.name == TO_JSON) {
                match &f.default {
                    Some(v) => self.value(v),
                    None => self.0 = true,
                }
            }
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            ast::ExprKind::Lit(ast::Lit::Str(s)) => self.0 |= s == TO_JSON,
            ast::ExprKind::Assign { target, value, .. } => {
                if let ast::ExprKind::Member { prop, .. } = &target.kind {
                    if prop.name == TO_JSON {
                        self.value(value);
                    }
                }
            }
            ast::ExprKind::Object(props) => props.iter().for_each(|p| match p {
                ast::ObjectProp::KeyValue(k, v) if k.name == TO_JSON => self.value(v),
                ast::ObjectProp::Shorthand(k) => self.0 |= k.name == TO_JSON,
                ast::ObjectProp::Method(f) if f.sig.name.name == TO_JSON => {
                    let mut may = MayThrow::default();
                    visit::walk_block(&f.body, &mut may);
                    self.0 |= may.0;
                }
                _ => {}
            }),
            _ => {}
        }
    }
}

impl FnCx<'_, '_> {
    /// Looked for once per check, with the program's traps ([`Self::program_facts`]):
    /// [`OWN_JSON_THROWS`] when an object of the program may have a `toJSON` of its own that throws
    /// ([`OwnJson`]), else 0.
    pub(super) fn find_own_json(&self) -> u16 {
        let mut find = OwnJson::default();
        for m in self.cx.modules.iter().filter(|m| !m.is_std) {
            visit::walk_module(&m.ast, &mut find);
        }
        u16::from(find.0) * OWN_JSON_THROWS
    }

    /// A call at `span` that writes a value of `targs`' type as JSON, outside a `try` with a
    /// `catch` in its function: the body throws what a `toJSON` of the program's classes throws,
    /// where the value may hold an object with one.
    pub(super) fn json_method_src(&mut self, targs: &[TyId], span: Span) {
        if !self.proxy_errors_count() {
            return;
        }
        if self.program_facts() & OWN_JSON_THROWS != 0
            && (targs.first()).is_none_or(|&t| self.may_hold_own_json(t))
        {
            if let Some(any) = self.any_ty() {
                self.cx.fn_sites.proxy_fields = true;
                self.proxy_field_spans.insert(span);
                self.throw_src(ThrowSrc::Direct(any, span));
                return;
            }
        }
        let methods = self.throwing_to_json();
        if methods.is_empty() || !(targs.first()).is_none_or(|&t| self.may_hold_instance(t)) {
            return;
        }
        self.cx.fn_sites.proxy_fields = true;
        self.proxy_field_spans.insert(span);
        for m in methods {
            // What one of a generic class throws doesn't say which instance it is of.
            let n = self.cx.fn_info(m).generics.len();
            let any = self.any_ty().unwrap_or(self.cx.ty.error);
            self.throw_src(ThrowSrc::Call(m, vec![any; n], span));
        }
    }

    /// The `toJSON` methods of the program's own classes that may throw. Every call of
    /// `JSON.stringify` asks, so only the definitions made since the last one are looked at.
    fn throwing_to_json(&mut self) -> Vec<DefId> {
        let (seen, mut found) = std::mem::take(&mut self.cx.throwing_to_json);
        let end = self.cx.info.len();
        // (A check by units: the app's definitions follow std's.)
        let from = seen.max(self.cx.unit_base as usize);
        for i in from..end {
            let Some(m) = self.own_to_json(i) else {
                continue;
            };
            let f = self.cx.fn_info(m);
            let Some(FnSource::Decl(d)) = f.source.get().filter(|_| !f.is_async) else {
                continue;
            };
            let mut may = MayThrow::default();
            let body = crate::body::driver::decl_body(self.cx.modules[f.module], d);
            visit::walk_block(body, &mut may);
            if may.0 {
                found.push(m);
            }
        }
        self.cx.throwing_to_json = (end.max(seen), found.clone());
        found
    }

    /// The `toJSON` method that definition `i`, a class of the program's own, declares.
    fn own_to_json(&self, i: usize) -> Option<DefId> {
        let DefInfo::Adt(a) = &self.cx.info[i] else {
            return None;
        };
        if a.kind != AdtKind::Class || self.cx.scopes[a.module].is_std {
            return None;
        }
        let m = a.methods.get(TO_JSON)?;
        let own = self.cx.fn_info(m.def).owner == Some(DefId(i as u32));
        (own && !m.is_static).then_some(m.def)
    }

    /// May a value of type `t` hold an instance of a class: is one, a dynamic value, an interface's
    /// or a type parameter's among what it holds?
    fn may_hold_instance(&mut self, t: TyId) -> bool {
        let mut is = |cx: &mut crate::ctx::Ctx, x: TyId| {
            cx.class_of(x).is_some() || matches!(cx.ty.kind(x), TyKind::Dyn(..) | TyKind::Param(_))
        };
        holds_by(self.cx, t, &mut is, &mut rustc_hash::FxHashSet::default())
    }

    /// May a value of type `t` hold an object with a `toJSON` of its own: is one of its type, a
    /// function (a record's), or what [`Self::may_hold_instance`] looks for, among what it holds?
    fn may_hold_own_json(&mut self, t: TyId) -> bool {
        let mut is = |cx: &mut crate::ctx::Ctx, x: TyId| match cx.ty.kind(x) {
            TyKind::Dyn(..) | TyKind::Param(_) | TyKind::FnPtr { .. } => true,
            TyKind::Adt(d, _) => {
                let own = |a: &crate::defs::AdtInfo| a.fields.iter().any(|f| f.name == TO_JSON);
                cx.adt(*d).is_some_and(own) || cx.class_of(x).is_some()
            }
            _ => cx.class_of(x).is_some(),
        };
        holds_by(self.cx, t, &mut is, &mut rustc_hash::FxHashSet::default())
    }
}
