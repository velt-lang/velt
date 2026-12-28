//! `{ ...x }` of a value `x` that may be a typed proxy or a view (`FnCx::may_be_typed_proxy`)
//! into an object of a fixed shape (#4711). Node reads a proxy's entries through its traps:
//! `ownKeys`, then for each key `getOwnPropertyDescriptor` and, where that is enumerable, `get`.
//! So where `x` is one (`Intrinsic::IsTypedProxy`), its entries are read once, where the spread
//! is written, into a list (std's `proxySpread`), and each field the literal takes from `x` is
//! the list's, converted to the field's type as any read through the proxy; a plain `x` is read
//! as without proxies:
//!
//! ```text
//! const <source> = IsTypedProxy(x) ? proxySpreadFields(x, "1:f…", "") as T : x;
//! { f: <source>.f, … }
//! ```
//!
//! `<source>` holds `x` itself, not counted, or an object lowering makes of the entries'
//! fields (`crate::spread_sources`): one branch, and a plain object's fields are read as
//! ever. No object of a class can be made so: a class instance's entries are a list, `<entries>`
//! (std's `proxySpread`), and its fields each `<proxy> ? proxySpreadGet(<entries>, "f") as F : x.f`.
//!
//! A key the proxy doesn't have is absent in the literal where its type lets it, and the
//! `TypeError` of an `undefined` in the field else. Keys the type of `x` doesn't name are left
//! out, as of any value whose type names fewer fields than it has. The literal's keys come in
//! the entries' order (`key_order::PLAN_PROXY`).
//!
//! `const { id, ...rest } = x` is such a spread too (`object_rest.rs`), of the keys the pattern
//! didn't take: as in JavaScript, no trap runs for a key it took (`SpreadRead::taken`).
//!
//! A host element has the keys `x`'s type lacks too (`jsx/open_spread.rs`): there the list the traps
//! gave is a variable of its own, `<listed>` (`SpreadRead::wants_entries`).

#[path = "spread_class.rs"]
mod spread_class;

use velt_common::Span;

use super::spread::Src;
use crate::body::object_rest::ReadEntries;
use crate::body::places::set_place_mode;
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, Intrinsic, TyId, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The temporaries of a spread source that may be a proxy (module docs).
pub(super) struct ProxySource {
    proxy: hir::Expr,
    entries: hir::Expr,
}

/// How a spread reads a source that may be a proxy ([`FnCx::proxy_source`]).
pub(super) enum ProxyRead {
    /// A class instance: each field from the entries where it is one.
    Entries(ProxySource),
    /// Any other object: from this place, as if it were none (`crate::spread_sources`).
    Object(hir::Expr, Option<ProxyOrder>),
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
    /// How a spread of the place `x` reads it (where `there`, a source that may be missing, says
    /// it is), its temporaries in `lets`: `None` when it can't be a proxy.
    pub(super) fn proxy_source(
        &mut self,
        x: &hir::Expr,
        there: Option<&hir::Expr>,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> Option<ProxyRead> {
        if !self.may_be_typed_proxy(x.ty) {
            return None;
        }
        let object = match self.adt_of(x.ty) {
            Some((d, _)) => self.cx.adt(d).filter(|a| a.kind != hir::AdtKind::Class),
            None => None,
        };
        let names = object.map(|a| a.fields.iter().map(|f| f.name.clone()).collect());
        match names {
            Some(names) => self.proxy_object(x, there, names, span, lets),
            None => (self.proxy_temps(x, there, span, lets)).map(ProxyRead::Entries),
        }
    }

    /// [`Self::proxy_source`] of an object of the fields `names`.
    fn proxy_object(
        &mut self,
        x: &hir::Expr,
        there: Option<&hir::Expr>,
        names: Vec<String>,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> Option<ProxyRead> {
        let mut fields = self.read_entries(x, Some(&names), span)?;
        let mut proxy = self.is_proxy(x, there, span);
        if self.spread_read.wants_entries {
            // Read once, for the object and for the keys that has no room for.
            proxy = self.temp("<proxy>", proxy, lets);
            set_place_mode(&mut proxy, UseMode::Copy);
            let none = self.mk(H::ArrayLit(vec![]), fields.ty, span);
            let list = self.spread_if(proxy.clone(), fields, none, span);
            fields = self.temp("<listed>", list, lets);
            self.spread_read.entries = Some(ReadEntries {
                proxy: proxy.clone(),
                list: fields.clone(),
                fields: names.len(),
            });
        }
        let copy = self.intrinsic(Intrinsic::AnyTo, vec![fields], x.ty, span);
        let source = match &x.kind {
            // Told missing by the source itself.
            H::UnwrapSome(whole, _) if there.is_some() => {
                let copy = self.coerce(copy, whole.ty);
                self.spread_if(proxy, copy, (**whole).clone(), span)
            }
            _ => self.spread_if(proxy, copy, x.clone(), span),
        };
        let whole = source.ty;
        let mut source = self.temp(crate::spread_sources::NAME, source, lets);
        // The variable says both (`crate::spread_sources`).
        let names: Vec<String> = (names.into_iter())
            .take(crate::key_order::MAX_PER_OBJECT_KEYS)
            .collect();
        let order = match source.kind {
            H::Local(l, _) if !names.is_empty() => Some(ProxyOrder {
                proxy: l,
                word: l,
                names,
            }),
            _ => None,
        };
        if whole != x.ty {
            source = self.mk(H::UnwrapSome(Box::new(source), UseMode::Borrow), x.ty, span);
        }
        Some(ProxyRead::Object(source, order))
    }

    /// The `fields` of a spread source, whose variables are in `lets`, for a caller that reads them
    /// later, each with whether it is optional.
    pub(super) fn held_fields(
        &mut self,
        fields: Vec<(String, hir::Expr, Src)>,
        lets: &mut [hir::Stmt],
    ) -> Vec<(String, hir::Expr, bool)> {
        // What runs before the caller reads them is not known here.
        self.hold_sources(lets);
        (fields.into_iter())
            .map(|(n, h, src)| {
                let optional = src.optional && !(src.presence && self.is_three_state(h.ty));
                (n, h, optional)
            })
            .collect()
    }

    /// Give the sources `lets` declares a reference of their own (`crate::spread_sources`).
    pub(super) fn hold_sources(&mut self, lets: &mut [hir::Stmt]) {
        for s in lets {
            let hir::StmtKind::Let {
                init: Some(init), ..
            } = &mut s.kind
            else {
                continue;
            };
            let list = crate::spread_sources::source(init)
                .is_some_and(|s| matches!(self.cx.ty.kind(s.fields.ty), hir::TyKind::Array(_)));
            if let (true, H::If { els, .. }) = (list, &mut init.kind) {
                let (ty, span) = (els.ty, els.span);
                let x = std::mem::replace(&mut **els, self.error_expr(span));
                **els = match x.kind {
                    H::Call { .. } => x,
                    _ => self.intrinsic(Intrinsic::Share, vec![x], ty, span),
                };
            }
        }
    }

    /// Whether `source` ([`ProxyRead::Object`]) has its field `index`, of type `fty`, which its type
    /// requires: a proxy may lack it.
    pub(super) fn source_gives(
        &mut self,
        source: &hir::Expr,
        index: u32,
        fty: TyId,
        span: Span,
    ) -> hir::Expr {
        let field = H::Field {
            base: Box::new(source.clone()),
            index,
            mode: UseMode::Borrow,
        };
        let field = self.mk(field, fty, span);
        let bool_ = self.cx.ty.bool_;
        self.intrinsic(Intrinsic::FieldPresent, vec![field], bool_, span)
    }

    /// Is the place `x`, also a `struct`, which is none itself, read out of an object that may be a
    /// proxy ([`Self::through_proxy`])?
    pub(super) fn proxied_place(&mut self, x: &hir::Expr) -> bool {
        self.program_makes_proxies() && self.through_proxy(x)
    }

    /// Is the place `x` read out of an object that may be a proxy (`p.q`, `p.list[i]`), whose trap
    /// each read runs? Its indices don't count: a spread evaluates them once (`pin_indices`).
    fn through_proxy(&mut self, x: &hir::Expr) -> bool {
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
        let read = self.read_entries(x, None, span)?;
        let proxy = self.is_proxy(x, there, span);
        let mut proxy = self.temp("<proxy>", proxy, lets);
        set_place_mode(&mut proxy, UseMode::Copy);
        let entries = self.only_if(&proxy, read, span);
        let entries = self.temp("<entries>", entries, lets);
        let source = ProxySource { proxy, entries };
        if self.spread_read.wants_entries {
            self.spread_read.entries = Some(ReadEntries {
                proxy: source.proxy.clone(),
                list: self.entry_list(&source, span),
                fields: 0,
            });
        }
        Some(source)
    }

    /// `cond ? v : undefined`.
    pub(super) fn only_if(&mut self, cond: &hir::Expr, v: hir::Expr, span: Span) -> hir::Expr {
        let nothing = hir::Nothing::Undefined;
        let maybe = self.cx.ty.option_of(v.ty, nothing);
        let v = self.coerce(v, maybe);
        let none = self.nothing_value(nothing, maybe, span);
        self.spread_if(cond.clone(), v, none, span)
    }

    /// Whether the place `x` is a proxy, where `there`.
    fn is_proxy(&mut self, x: &hir::Expr, there: Option<&hir::Expr>, span: Span) -> hir::Expr {
        let bool_ = self.cx.ty.bool_;
        let mut is = self.intrinsic(Intrinsic::IsTypedProxy, vec![x.clone()], bool_, span);
        if let Some(there) = there {
            let no = self.mk(H::Lit(hir::Lit::Bool(false)), bool_, span);
            is = self.spread_if(there.clone(), is, no, span);
        }
        is
    }

    /// The entries of the place `x`, which is a proxy, read through its traps: std's
    /// `proxySpread` list, or for the fields `names`, `proxySpreadFields`'s.
    fn read_entries(
        &mut self,
        x: &hir::Expr,
        names: Option<&[String]>,
        span: Span,
    ) -> Option<hir::Expr> {
        let any = self.any_ty()?;
        // A proxy holds none of its type's fields, so it converts even where the type holds a
        // lock (`FnCx::typed_proxy_branch`).
        let outer = std::mem::replace(&mut self.typed_proxy_branch, true);
        let held = self.share_if_place(x.clone());
        let boxed = self.box_value_dynamic(held, any, crate::any::Dynamic::Any);
        self.typed_proxy_branch = outer;
        let boxed = ty::Any::of(boxed.ok()?);
        let taken = std::mem::take(&mut self.spread_read.taken);
        let taken = ty::Str::of(self.keys_lit(&taken, span));
        let names = names.map(|names| ty::Str::of(self.keys_lit(names, span)));
        // A trap's error is never a compile error (`FnCx::proxy_field_src`).
        let goes = self.proxy_errors_count();
        if goes {
            self.cx.fn_sites.proxy_fields = true;
            self.note_throwing(span);
        }
        let list = self.cx.ty.array(any);
        Some(match (names, goes) {
            (Some(names), true) => {
                hooks::proxy_spread_fields(boxed, names, taken).emit(self, list, span)
            }
            (Some(names), false) => {
                hooks::proxy_spread_fields_uncaught(boxed, names, taken).emit(self, list, span)
            }
            (None, true) => hooks::proxy_spread(boxed, taken).emit(self, list, span),
            (None, false) => hooks::proxy_spread_uncaught(boxed, taken).emit(self, list, span),
        })
    }

    /// `keys` as one string, which std's hooks take apart (`keyList`): each with its length
    /// before it.
    fn keys_lit(&mut self, keys: &[String], span: Span) -> hir::Expr {
        let one = |k: &String| format!("{}:{k}", k.encode_utf16().count());
        self.str_lit(&keys.iter().map(one).collect::<String>(), span)
    }

    /// Field `f` of a spread source, `plain` where it is no proxy, and in `src` whether it is
    /// there.
    pub(super) fn proxy_entry(
        &mut self,
        p: &ProxySource,
        f: &crate::defs::FieldInfo,
        plain: hir::Expr,
        src: &mut Src,
        span: Span,
    ) -> hir::Expr {
        let yes = self.mk(H::Lit(hir::Lit::Bool(true)), self.cx.ty.bool_, span);
        if f.optional {
            let guard = self.source_guard(src, span).unwrap_or(yes);
            src.guard = Some(self.proxy_spread_has(p, &f.name, guard, span));
            src.own = false;
        } else {
            src.given = Some(self.proxy_spread_has(p, &f.name, yes, span));
        }
        self.proxy_spread_read(p, &f.name, plain, span)
    }

    /// Field `name` of a spread source, `plain` where it is no proxy.
    fn proxy_spread_read(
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
        let expected = crate::view_refusal::early::expected(self.cx, "mark: views asked: spread");
        let views = &mut self.cx.object_impls.views;
        if expected && !views.casts.contains(&v.span) {
            views.casts.push(v.span);
        }
        let v = self.intrinsic(Intrinsic::AnyTo, vec![v], plain.ty, span);
        self.spread_if(p.proxy.clone(), v, plain, span)
    }

    /// Whether a spread source has field `name`, `plain` where it is no proxy.
    fn proxy_spread_has(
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
