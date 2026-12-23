//! `{ ...x }` of a value `x` that may be a typed proxy or a view (`FnCx::may_be_typed_proxy`)
//! into an object of a fixed shape (#4711). Node reads a proxy's entries through its traps:
//! `ownKeys`, then for each key `getOwnPropertyDescriptor` and, where that is enumerable, `get`.
//! So where `x` is one (`Intrinsic::IsTypedProxy`), its entries are read once, where the spread
//! is written, into a list (std's `proxySpread`), and each field the literal takes from `x` is
//! the list's, converted to the field's type as any read through the proxy; a plain `x` is read
//! as without proxies:
//!
//! ```text
//! const <proxy> = IsTypedProxy(x);
//! const <entries> = <proxy> ? proxySpread(x, []) : undefined;
//! { f: <proxy> ? proxySpreadGet(<entries>, "f") as F : x.f, … }
//! ```
//!
//! A key the proxy doesn't have is absent in the literal where its type lets it, and the
//! `TypeError` of an `undefined` in the field else. Keys the type of `x` doesn't name are left
//! out, as of any value whose type names fewer fields than it has. The literal's keys come in
//! the entries' order (`key_order::PLAN_PROXY`).
//!
//! `const { id, ...rest } = x` is such a spread too (`object_rest.rs`), of the keys the pattern
//! didn't take: as in JavaScript, no trap runs for a key it took (`FnCx::rest_taken`).

use velt_common::Span;

use super::spread::Src;
use crate::body::places::set_place_mode;
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, Intrinsic, TyId, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The temporaries of a spread source that may be a proxy (module docs).
pub(super) struct ProxySource {
    proxy: hir::Expr,
    entries: hir::Expr,
}

/// The order of a proxy's entries among the fields a spread reads, for the literal's plan
/// (`key_order::PLAN_PROXY`).
#[derive(Clone)]
pub(crate) struct ProxyOrder {
    /// The variable saying whether the source is a proxy.
    pub proxy: hir::LocalId,
    /// The variable holding the order, a key order word of `names`.
    pub word: hir::LocalId,
    pub names: Vec<String>,
}

impl FnCx<'_, '_> {
    /// The temporaries for a spread of the place `x` (read where `there`, a source that may be
    /// missing, says it is): `None` when it can't be a proxy.
    pub(super) fn proxy_source(
        &mut self,
        x: &hir::Expr,
        there: Option<&hir::Expr>,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> Option<ProxySource> {
        match self.may_be_typed_proxy(x.ty) {
            true => self.proxy_temps(x, there, span, lets),
            false => None,
        }
    }

    /// Is the place `x` read out of an object that may be a proxy (`p.q`, `p.list[i]`), whose trap
    /// each read runs? Its indices don't count: a spread evaluates them once (`pin_indices`).
    pub(super) fn through_proxy(&mut self, x: &hir::Expr) -> bool {
        match &x.kind {
            H::Field { base, .. } => self.may_be_typed_proxy(base.ty) || self.through_proxy(base),
            H::Index { base, .. } | H::UnwrapSome(base, _) => self.through_proxy(base),
            H::Local(..) | H::Global(_) => false,
            _ => true,
        }
    }

    /// [`Self::proxy_source`] of a place `x` that may be one.
    fn proxy_temps(
        &mut self,
        x: &hir::Expr,
        there: Option<&hir::Expr>,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> Option<ProxySource> {
        let read = self.read_entries(x, span)?;
        let proxy = self.is_proxy_temp(x, there, span, lets);
        let entries = self.only_if(&proxy, read, span);
        let entries = self.temp("<entries>", entries, lets);
        Some(ProxySource { proxy, entries })
    }

    /// `cond ? v : undefined`.
    pub(super) fn only_if(&mut self, cond: &hir::Expr, v: hir::Expr, span: Span) -> hir::Expr {
        let nothing = hir::Nothing::Undefined;
        let maybe = self.cx.ty.option_of(v.ty, nothing);
        let v = self.coerce(v, maybe);
        let none = self.nothing_value(nothing, maybe, span);
        self.spread_if(cond.clone(), v, none, span)
    }

    /// Whether the place `x` is a proxy, where `there`, in a temporary.
    fn is_proxy_temp(
        &mut self,
        x: &hir::Expr,
        there: Option<&hir::Expr>,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        let bool_ = self.cx.ty.bool_;
        let mut is = self.intrinsic(Intrinsic::IsTypedProxy, vec![x.clone()], bool_, span);
        if let Some(there) = there {
            let no = self.mk(H::Lit(hir::Lit::Bool(false)), bool_, span);
            is = self.spread_if(there.clone(), is, no, span);
        }
        let mut proxy = self.temp("<proxy>", is, lets);
        set_place_mode(&mut proxy, UseMode::Copy);
        proxy
    }

    /// The entries of the place `x`, which is a proxy, read through its traps (`proxySpread`).
    fn read_entries(&mut self, x: &hir::Expr, span: Span) -> Option<hir::Expr> {
        let any = self.any_ty()?;
        // A proxy holds none of its type's fields, so it converts even where the type holds a
        // lock (`FnCx::typed_proxy_branch`).
        let outer = std::mem::replace(&mut self.typed_proxy_branch, true);
        let held = self.share_if_place(x.clone());
        let boxed = self.box_value_dynamic(held, any, crate::any::Dynamic::Any);
        self.typed_proxy_branch = outer;
        let boxed = ty::Any::of(boxed.ok()?);
        let taken = std::mem::take(&mut self.rest_taken);
        let taken = taken.iter().map(|n| self.str_lit(n, span)).collect();
        let taken = ty::Array::of(self.str_list(taken, span));
        // A trap's error is never a compile error (`FnCx::proxy_field_src`).
        let goes = self.proxy_errors_count();
        if goes {
            self.cx.fn_sites.proxy_fields = true;
            self.proxy_field_spans.insert(span);
        }
        let list = self.cx.ty.array(any);
        Some(match goes {
            true => hooks::proxy_spread(boxed, taken).emit(self, list, span),
            false => hooks::proxy_spread_uncaught(boxed, taken).emit(self, list, span),
        })
    }

    /// Field `name` of a spread source, `plain` where it is no proxy.
    pub(super) fn proxy_spread_read(
        &mut self,
        p: &ProxySource,
        name: &str,
        plain: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let Some(any) = self.any_ty() else {
            return plain;
        };
        let (entries, key) = self.proxy_spread_key(p, name, span);
        let v = hooks::proxy_spread_get(entries, key).emit(self, any, span);
        // A field read through a view may be a view in turn, as any read of it.
        let views = &mut self.cx.object_impls.views;
        if views.expected && !views.casts.contains(&v.span) {
            views.casts.push(v.span);
        }
        let v = self.intrinsic(Intrinsic::AnyTo, vec![v], plain.ty, span);
        self.spread_if(p.proxy.clone(), v, plain, span)
    }

    /// Whether a spread source has field `name`, `plain` where it is no proxy.
    pub(super) fn proxy_spread_has(
        &mut self,
        p: &ProxySource,
        name: &str,
        plain: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let (entries, key) = self.proxy_spread_key(p, name, span);
        let bool_ = self.cx.ty.bool_;
        let v = hooks::proxy_spread_has(entries, key).emit(self, bool_, span);
        self.spread_if(p.proxy.clone(), v, plain, span)
    }

    fn proxy_spread_key(
        &mut self,
        p: &ProxySource,
        name: &str,
        span: Span,
    ) -> (
        hooks::Arg<ty::Array<ty::Any>, hir::Expr>,
        hooks::Arg<ty::Str, hir::Expr>,
    ) {
        let entries = self.entry_list(p, span);
        (
            ty::Array::of(entries),
            ty::Str::of(self.str_lit(name, span)),
        )
    }

    /// The entries of the source, a proxy.
    fn entry_list(&mut self, p: &ProxySource, span: Span) -> hir::Expr {
        let mut entries = p.entries.clone();
        set_place_mode(&mut entries, UseMode::Borrow);
        let list = self.cx.ty.opt_payload(entries.ty).unwrap_or(entries.ty);
        self.mk(
            H::UnwrapSome(Box::new(entries), UseMode::Borrow),
            list,
            span,
        )
    }

    /// Give the `fields` of a spread the order a proxy's entries come in.
    pub(super) fn note_proxy_order(
        &mut self,
        p: &ProxySource,
        fields: &mut [(String, hir::Expr, Src)],
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) {
        if fields.is_empty() {
            return;
        }
        // The word has room for this many.
        let most = crate::key_order::MAX_PER_OBJECT_KEYS;
        let names: Vec<String> = fields.iter().map(|f| f.0.clone()).take(most).collect();
        let entries = self.entry_list(p, span);
        let lits = names.iter().map(|n| self.str_lit(n, span)).collect();
        let list = self.str_list(lits, span);
        let u64_ = self.cx.ty.u64;
        let word = hooks::proxy_spread_order(ty::Array::of(entries), ty::Array::of(list))
            .emit(self, u64_, span);
        let none = self.mk(H::Lit(hir::Lit::Int(0)), u64_, span);
        let word = self.spread_if(p.proxy.clone(), word, none, span);
        let word = self.temp("<order>", word, lets);
        if let (H::Local(proxy, _), H::Local(word, _)) = (&p.proxy.kind, &word.kind) {
            let (proxy, word) = (*proxy, *word);
            fields[0].2.proxy = Some(ProxyOrder { proxy, word, names });
        }
    }

    fn str_list(&mut self, strs: Vec<hir::Expr>, span: Span) -> hir::Expr {
        let t = self.cx.ty.array(self.cx.ty.str_);
        self.mk(H::ArrayLit(strs), t, span)
    }

    /// `cond ? then : els`, of the type of `els`.
    pub(super) fn spread_if(
        &mut self,
        cond: hir::Expr,
        then: hir::Expr,
        els: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let t: TyId = els.ty;
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        self.mk(kind, t, span)
    }
}
