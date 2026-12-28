//! Narrowing of module variables (#1280, #1168): a module-level `let` or `const`
//! that a condition proves non-null (`if (handler) handler();`,
//! `if (!ctx) return; ctx.m()`) reads as its payload, as TypeScript narrows it.
//!
//! Any call may run code that reassigns a module variable (a function of its module, a
//! callback, a getter, another task across an `await`), and TypeScript keeps the narrowing
//! anyway. So a narrowed module variable gets a *token*, a hidden unit local of the frame whose
//! facts live in the scopes like a local's, and each narrowed read checks the value where it
//! happens, as `x!` does (in JavaScript's order: `B.n = clear()` writes the object `B` held
//! before the call): when something set the variable to `null` in between, the read stops with
//! a `TypeError` where JavaScript would go on with `null`; it never reads `null` as an object.
//! Field paths of the variable are checked again by lowering (`field_narrow`). Assigning the
//! variable in the function drops the narrowing (and narrows it to what was assigned), and so
//! does a loop that assigns it, from the loop on. Closures and nested functions start without the
//! facts of the function they are made in.
//!
//! A variable of a union type tested by `typeof`, by a literal or by a type predicate, switched
//! on, or assigned a value reads as the member that is left, or as the union of those that are
//! where the whole union doesn't fit, and a `string` as the literal it is known to be (`literal_facts`),
//! both checked where they are read, on a reference of the read's own.
//!
//! The token is also the root of narrowed field paths of the variable (`field_narrow`):
//! `if (R.t !== null) R.t.name` on a module `const R`.

use velt_common::Span;
use velt_syntax::ast;

use super::{FnCx, LocalKind, Want};
use crate::ctx::Item;
use crate::defs::DefInfo;
use crate::hir::{self, DefId, ExprKind as H, LocalId, TyId};

/// A module variable some condition of this function tested: its global, its name, the token.
#[derive(Clone)]
pub(crate) struct GlobalToken {
    pub(super) def: DefId,
    pub(super) name: String,
    pub(super) token: LocalId,
}

/// The members (variant, type) a module variable is narrowed to, and the type of their value.
struct Left {
    members: Vec<(u32, TyId)>,
    ty: TyId,
}

impl FnCx<'_, '_> {
    /// The module declaration that `e` names unless a local shadows it.
    /// `(x = v)` names `x`, as for locals (`named_local`). Use the declaration
    /// even for a constant evaluated at each use. A later body can make it
    /// module state (`kept_consts::keep`), and the same field path must
    /// narrow either way. Reads still check the value after a call.
    pub(crate) fn module_var(&mut self, e: &ast::Expr) -> Option<DefId> {
        let id = match &e.kind {
            ast::ExprKind::Ident(i) => i,
            ast::ExprKind::Paren(inner) => return self.module_var(inner),
            ast::ExprKind::Assign {
                op: None, target, ..
            } => return self.module_var(target),
            _ => return None,
        };
        if self.is_local_name(&id.name) {
            return None;
        }
        let Some(Item::Def(d)) = self.cx.lookup_item_at(self.module, &id.name, id.span) else {
            return None;
        };
        if !matches!(self.cx.info[d.0 as usize], DefInfo::Global(_)) {
            return None;
        }
        crate::body::driver::ensure_global(self.cx, d);
        match &self.cx.info[d.0 as usize] {
            // A C variable can change independently of the program.
            DefInfo::Global(g) if !g.src.c_const && g.src.c_global.is_none() => Some(d),
            _ => None,
        }
    }

    /// The token of module variable `e` ([`Self::module_var`]), created when missing.
    pub(crate) fn global_token(&mut self, e: &ast::Expr) -> Option<LocalId> {
        let d = self.module_var(e)?;
        if let Some(t) = self.f.global_tokens.iter().find(|t| t.def == d) {
            return Some(t.token);
        }
        let name = self.cx.global(d)?.name.clone();
        let unit = self.cx.ty.unit;
        let token = self.new_local(
            "<narrowed module variable>",
            unit,
            false,
            e.span,
            LocalKind::Temp,
        );
        self.f.global_tokens.push(GlobalToken {
            def: d,
            name,
            token,
        });
        Some(token)
    }

    /// Module variable `e` of a union type or `string` (or a nullable one), for a test of what it
    /// holds: its token, whether it is nullable, its type without the nothings, and those.
    pub(super) fn global_with_members(
        &mut self,
        e: &ast::Expr,
    ) -> Option<(LocalId, bool, TyId, Option<hir::Nothing>)> {
        let d = self.module_var(e)?;
        let g = self.cx.global(d).filter(|g| !g.weak)?;
        let (ty, nothing) = (g.ty, self.cx.ty.nothing_of(g.ty));
        let core = self.cx.ty.core(ty);
        let u = core.unwrap_or(ty);
        if u != self.cx.ty.str_ && self.cx.union_def(u).is_none() {
            return None;
        }
        Some((self.global_token(e)?, core.is_some(), u, nothing))
    }

    /// The token of module variable `e`, of a union type or nullable, for a `switch` on it.
    pub(super) fn switched_global(&mut self, e: &ast::Expr) -> Option<LocalId> {
        match self.global_with_members(e) {
            Some((t, ..)) => Some(t),
            None => self.nullable_global(e),
        }
    }

    /// The type of what token or local `l` stands for: a module variable's, a field path's as a
    /// test last found it, or the local's own.
    pub(super) fn narrowable_ty(&self, l: LocalId) -> TyId {
        (self.token_global_ty(l).or_else(|| self.token_path_ty(l)))
            .unwrap_or_else(|| self.local_ty(l))
    }

    /// The members a read of module variable `d` can hold here, when narrowed.
    pub(super) fn live_global_members(&self, d: DefId) -> Option<Vec<u32>> {
        let found = self.f.global_tokens.iter().find(|t| t.def == d)?;
        self.allowed_members(found.token)
    }

    /// The members module variable `e` is narrowed to: some of its union's, not all of them.
    pub(super) fn narrowed_global_members(&mut self, e: &ast::Expr) -> Option<Vec<u32>> {
        let t = self.existing_global_token(e)?;
        let ty = self.token_global_ty(t)?;
        let union = self.cx.ty.core(ty).unwrap_or(ty);
        let all = self.cx.union_members(union)?;
        self.allowed_members(t)
            .filter(|vs| !vs.is_empty() && vs.len() < all.len())
    }

    /// Is `e` a module variable narrowed to some members of its union?
    pub(crate) fn is_narrowed_global(&mut self, e: &ast::Expr) -> bool {
        self.narrowed_global_members(e).is_some()
    }

    /// The name of the module variable whose token is `t`.
    pub(super) fn token_global_name(&self, t: LocalId) -> Option<&str> {
        let mut tokens = self.f.global_tokens.iter();
        tokens.find(|g| g.token == t).map(|g| g.name.as_str())
    }

    /// The object of `object.prop` (`call`: of a method call): a module variable narrowed to some
    /// members of its union is read as the union where that gives the same, so a call that set
    /// it to another member since changes what is read, as in JavaScript, and stops nothing
    /// (`st = { kind: "loading" }; await load(); st.kind`).
    pub(crate) fn member_receiver(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        call: bool,
    ) -> hir::Expr {
        if call {
            if let Some(shared) = self.shared_method_object(object, &prop.name) {
                return shared;
            }
        }
        if !self.reads_alike(object, prop, call) {
            return self.receiver_expr(object);
        }
        let mut inner = object;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        if !self.shared_receivers.contains(&inner.span) {
            self.shared_receivers.push(inner.span);
        }
        self.receiver_expr(object)
    }

    /// The union (without its nothings) of module variable `e`, or of a checked copy of one
    /// (`const c = st`, `checked_copies`), when it is narrowed to some of its members: them all.
    fn narrowed_whole(&mut self, e: &ast::Expr) -> Option<Vec<TyId>> {
        let ty = match self.named_local(e) {
            Some(l) if self.is_unsure_copy(l) && self.allowed_members(l).is_some() => {
                self.local_ty(l)
            }
            None if self.is_narrowed_global(e) => {
                let t = self.existing_global_token(e)?;
                self.token_global_ty(t)?
            }
            _ => return None,
        };
        let union = self.cx.ty.core(ty).unwrap_or(ty);
        self.cx.union_members(union)
    }

    /// Is `e` a narrowed module variable (or a copy) whose union has literals of one type alone
    /// (`"on" | "off"`)? An operator takes any of them as that type.
    pub(crate) fn narrowed_literals(&mut self, e: &ast::Expr) -> bool {
        let Some(all) = self.narrowed_whole(e) else {
            return false;
        };
        let base = self.cx.widened(all[0]);
        (all.iter()).all(|&m| self.cx.lit_value(m).is_some() && self.cx.widened(m) == base)
    }

    /// Does `prop` have one type on every member of the union `object` is declared with (or
    /// literal types, a discriminant), of which it is narrowed to some?
    fn reads_alike(&mut self, object: &ast::Expr, prop: &ast::Ident, call: bool) -> bool {
        let Some(all) = self.narrowed_whole(object) else {
            return false;
        };
        if call && prop.name == "toString" {
            return true;
        }
        if !call && prop.name == "length" {
            let str_ = self.cx.ty.str_;
            return (all.iter()).all(|&m| self.cx.ty.array_elem(m).is_some())
                || (all.iter()).all(|&m| self.cx.widened(m) == str_);
        }
        let mut first = None;
        all.iter().all(|&m| {
            let sig = match call {
                true => self.method_param_tys(m, prop, prop.span),
                false => (self.field_of(m, &prop.name)).map(|(_, f)| match self.cx.lit_value(f) {
                    Some(v) => (vec![], self.cx.lit_base(&v)),
                    None => (vec![], f),
                }),
            };
            sig.is_some() && *first.get_or_insert_with(|| sig.clone()) == sig
        })
    }

    /// The token of nullable module variable `e`, for a null or truthiness test.
    pub(crate) fn nullable_global(&mut self, e: &ast::Expr) -> Option<LocalId> {
        let d = self.module_var(e)?;
        let ty = self.cx.global(d)?.ty;
        self.cx.ty.opt_payload(ty)?;
        self.global_token(e)
    }

    /// The token of module variable `e` if a test in this function made one.
    pub(crate) fn existing_global_token(&mut self, e: &ast::Expr) -> Option<LocalId> {
        if self.f.global_tokens.is_empty() {
            return None;
        }
        let d = self.module_var(e)?;
        let found = self.f.global_tokens.iter().find(|t| t.def == d);
        found.map(|t| t.token)
    }

    /// The tokens of the module variables named `name` (code that assigns `name`; a local of
    /// that name shadowing them only drops more).
    pub(crate) fn global_tokens_named(&self, name: &str) -> Vec<LocalId> {
        let tokens = self.f.global_tokens.iter();
        tokens.filter(|t| t.name == name).map(|t| t.token).collect()
    }

    /// The type of the module variable whose token is `t`.
    pub(crate) fn token_global_ty(&self, t: LocalId) -> Option<TyId> {
        let mut tokens = self.f.global_tokens.iter();
        let d = tokens.find(|g| g.token == t).map(|g| g.def)?;
        self.cx.global(d).map(|g| g.ty)
    }

    /// A read of module variable `d` (named at `span`) that a null test narrowed: its payload,
    /// checked where it is read. `None` when it is not narrowed here, or when the read does not
    /// need the payload (`needs_payload`).
    pub(crate) fn narrowed_global(
        &mut self,
        d: DefId,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        if self.f.global_tokens.is_empty() {
            return None;
        }
        let raw = self.cx.global(d)?.ty;
        if !self.needs_payload(span, exp, want, false, raw) {
            return None;
        }
        let found = self.f.global_tokens.iter().find(|t| t.def == d);
        let t = found.map(|t| t.token)?;
        let nullable = self.cx.ty.core(raw).is_some();
        if nullable && !self.is_narrowed(t) {
            return None;
        }
        let u = self.cx.ty.core(raw).unwrap_or(raw);
        let string = u == self.cx.ty.str_ && self.is_known_string(t);
        // The whole union where it does: only what needs the member is checked.
        let whole = want == Want::BorrowMut
            || self.shared_receivers.contains(&span)
            || exp.is_some_and(|x| self.fits_as_is(u, x));
        let member = match whole {
            true => None,
            false => self.global_members(t, u, span),
        };
        if !nullable && !string && member.is_none() {
            return None;
        }
        let g = self.cx.global(d)?;
        let ty = g.ty;
        // The name as written (`cur`, not the qualified `state::cur`).
        let name = g.name.rsplit("::").next().unwrap_or(&g.name).to_string();
        if !nullable {
            let taken = if member.is_some() { Want::Move } else { want };
            let read = self.global_read(d, taken, span);
            return Some(match member {
                Some(m) => self.taken_members(read, m, &name, span),
                None => self.string_read(t, read, exp, want),
            });
        }
        self.present_payload(ty)?;
        let what = self.cx.ty.nothing_of(ty).map_or("null", |n| match n {
            hir::Nothing::Both => "null or undefined",
            n => n.word(),
        });
        let msg =
            format!("TypeError: `{name}` was checked, but it was set to {what} before this read");
        // Taken by value: another reference to what the module state keeps (`global_read`).
        let read = match want {
            _ if member.is_some() => self.global_read(d, Want::Move, span),
            Want::Move => self.global_read(d, Want::Move, span),
            _ => self.mk(H::Global(d), ty, span),
        };
        // As `x!` reads it (`non_null`), which keeps the value alive for its use when a call
        // clears the variable meanwhile (#1161).
        let h = self.checked_present(read, &msg, None, false, span);
        Some(match member {
            Some(m) => self.taken_members(h, m, &name, span),
            None => self.string_read(t, h, exp, want),
        })
    }

    /// The members (variant, type) of union `u` that the module variable with token `t` is
    /// narrowed to, and the type of a value of them; `None` when all of them are left, or none.
    fn global_members(&mut self, t: LocalId, u: TyId, span: Span) -> Option<Left> {
        let all = self.cx.union_members(u)?;
        let vs = self.allowed_members(t)?;
        if vs.is_empty() || vs.len() >= all.len() {
            return None;
        }
        let members: Vec<(u32, TyId)> = vs.iter().map(|&v| (v, all[v as usize])).collect();
        let ty = match members[..] {
            [(_, m)] => m,
            _ => {
                let types: Vec<TyId> = members.iter().map(|(_, m)| *m).collect();
                self.cx.union_of(&types, false, span)
            }
        };
        Some(Left { members, ty })
    }

    /// `read`, a value that field or module variable `name` with token `t` gave, as one of the
    /// members tests left of it, checked; `None` when all of them are left, or none.
    pub(super) fn checked_left(
        &mut self,
        t: LocalId,
        read: hir::Expr,
        name: &str,
    ) -> Option<hir::Expr> {
        let span = read.span;
        let left = self.global_members(t, read.ty, span)?;
        let read = match self.cx.is_copy(read.ty) {
            true => read,
            false => self.share_if_place(read),
        };
        Some(self.taken_members(read, left, name, span))
    }

    /// The value of `read`, a union value of its own (another reference to what module variable
    /// `name` holds), as one of the members `left`, checked where it is read: a call since the
    /// test may have set the variable to a value of another type.
    fn taken_members(&mut self, read: hir::Expr, left: Left, name: &str, span: Span) -> hir::Expr {
        use hir::PatKind as P;
        let ty = read.ty;
        let (def, _) = (self.cx.union_def(ty)).expect("ICE: a narrowed module variable is a union");
        let held = self.new_local("<module variable>", ty, false, span, LocalKind::Temp);
        let mut arms = vec![];
        for (variant, m) in left.members {
            let (sub, value) = self.checked_member(m, span);
            let args = vec![sub];
            arms.push(hir::Arm {
                pat: self.pat(P::Variant { def, variant, args }, ty, span),
                guard: None,
                body: self.coerce(value, left.ty),
            });
        }
        let msg = format!(
            "TypeError: `{name}` was checked, but it was set to a value of another type before this read"
        );
        let msg = self.str_lit(&msg, span);
        let never = self.cx.ty.never;
        let fail = self.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span);
        arms.push(hir::Arm {
            pat: self.pat(P::Wildcard, ty, span),
            guard: None,
            body: fail,
        });
        let scrutinee = Box::new(self.mk(H::Local(held, hir::UseMode::Borrow), ty, span));
        let value = self.mk(H::Match { scrutinee, arms }, left.ty, span);
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Let {
                    local: held,
                    init: Some(read),
                },
                span,
            }],
            value: Some(Box::new(value)),
            span,
        };
        self.mk(H::Block(block), left.ty, span)
    }

    /// The pattern of a member of type `m` of a borrowed union value, and the value it binds.
    fn checked_member(&mut self, m: TyId, span: Span) -> (hir::Pat, hir::Expr) {
        use hir::PatKind as P;
        if self.cx.lit_value(m).is_some() {
            return (self.pat(P::Wildcard, m, span), self.lit_const(m, span));
        }
        let copy = self.cx.is_copy(m);
        let mode = if copy {
            hir::UseMode::Copy
        } else {
            hir::UseMode::Borrow
        };
        let b = self.new_local("<checked member>", m, false, span, LocalKind::Bind);
        let read = self.mk(H::Local(b, mode), m, span);
        let value = match copy {
            true => read,
            false => self.intrinsic(hir::Intrinsic::Share, vec![read], m, span),
        };
        (self.pat(P::Binding(b, mode), m, span), value)
    }
}
