//! An array pattern taking apart an array literal (`const [a, s] = [1, "s"]`, and the hidden
//! declaration of a destructuring assignment, `[x, s] = [x + 1, s + "!"]`): as in TypeScript,
//! the pattern types the literal as a tuple, so each element keeps its own type instead of the
//! union of all of them. The elements are evaluated in order into hidden temporaries, then each
//! is bound to its pattern (with its default), as JavaScript evaluates the whole literal before
//! taking it apart:
//!
//! ```text
//! const [a, b = d] = [e1, e2];   →   const #d1 = e1; const #d2 = e2; const a = #d1; const b = #d2 ?? d;
//! ```
//!
//! Only a literal without spreads or holes, at least as long as the pattern, and a pattern
//! without a rest; `[…] as const` counts as the literal. A literal of literals of one type
//! (`[10, 20]`) already has their type and is taken apart as it is (`pattern_tuples`).
//!
//! A pattern taking apart an `any` (`const [a, b] = v`, `const { p, q = 1 } = v`) reads each
//! element or property through the `any` (`v[0]`, `v.p`), each an `any`, as TypeScript types
//! them (an array pattern from what `anyElements` gives for `v`: a `Set`'s values, a string's
//! characters); a default applies where the read gives `undefined` (`v.q === undefined ? 1 : v.q`).
//!
//! An object pattern with a computed key (`const { [k]: v } = r`, the parser's `[k]` key) reads
//! each property the same way: `r[k]` for a key naming a variable, the member a `[KEY]` naming
//! a module constant (a string or a symbol) stands for.

use std::borrow::Cow;

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_common::Span;
use velt_syntax::ast::{self, Expr, ExprKind as E, PatternKind as P, VarDecl, VarKind};

use super::consume::Synth;
use super::pattern_defaults::{ident, mk, pat};
use super::{FnCx, Want};
use crate::any::Dynamic;
use crate::hir;
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The elements of the array literal `e` (in parentheses, or `as const`), if it has neither a
/// spread nor a hole.
fn literal_elems(e: &Expr) -> Option<Cow<'_, [Expr]>> {
    match &e.kind {
        E::Paren(inner) => literal_elems(inner),
        E::Cast { expr, ty } if super::expr::member::is_as_const(ty) => literal_elems(expr),
        E::Array(items)
            if !items.iter().any(|x| {
                matches!(&x.kind, E::Spread(_))
                    || matches!(&x.kind, E::Ident(i) if i.name == velt_syntax::ARRAY_HOLE)
            }) =>
        {
            Some(Cow::Borrowed(items))
        }
        // A packed array of numbers: its elements as the expressions they stand for.
        E::NumArray(n) => Some(Cow::Owned(n.exprs(e.span.file))),
        _ => None,
    }
}

/// Are `items` literals of one type (`[10, 20]`, `["a", "b"]`)? Their element type is
/// already that type, so the pattern takes the literal apart as it is (`pattern_tuples`).
fn same_kind_literals(items: &[Expr]) -> bool {
    let kind = |x: &Expr| match &x.kind {
        E::Lit(ast::Lit::Int { suffix: None, .. } | ast::Lit::Float { suffix: None, .. }) => {
            Some(0)
        }
        E::Lit(ast::Lit::Str(_)) => Some(1),
        E::Lit(ast::Lit::Bool(_)) => Some(2),
        _ => None,
    };
    let first = items.first().and_then(kind);
    first.is_some() && items.iter().all(|x| kind(x) == first)
}

/// The temporary of an element whose variable is assigned later (`FnCx::literal_temps`).
pub(super) const ASSIGNED_LATER: &str = "#e@";

/// Is `name` a temporary that a pattern takes a value apart from, or the hidden variable that a place
/// is assigned from (`expr/assign_pattern.rs`)? It keeps what the value is, a group of a match that may
/// be missing too (`expr/group_locals.rs`).
pub(super) fn is_pattern_temp(name: &str) -> bool {
    let prefixes = [ASSIGNED_LATER, "#d", "#e"];
    let number = prefixes.iter().find_map(|p| name.strip_prefix(p));
    number.is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
        || name.starts_with("<destructured ")
}

/// The name that the element pattern `p` binds its element whole to, with or without a default;
/// `None` for one that takes it apart or drops it.
fn bound_name(p: &ast::Pattern) -> Option<&str> {
    match &p.kind {
        P::Ident(name) => Some(&name.name),
        P::Default { pattern, .. } => bound_name(pattern),
        P::Wildcard | P::Object { .. } | P::Array { .. } => None,
    }
}

impl FnCx<'_, '_> {
    /// Evaluate the elements `items` into hidden temporaries, in order, and list each pattern
    /// of `elems` with the temporary it takes apart (`binds`). A nested array pattern without a
    /// default or rest over a nested literal is taken apart the same way, so its elements keep
    /// their types too.
    fn literal_temps(
        &mut self,
        elems: &[ast::Pattern],
        items: &[Expr],
        binds: &mut Vec<(ast::Pattern, Expr)>,
        out: &mut Vec<hir::Stmt>,
    ) {
        for (k, x) in items.iter().enumerate() {
            let p = elems.get(k);
            if let Some(ast::Pattern {
                kind:
                    P::Array {
                        elems: inner,
                        rest: None,
                    },
                ..
            }) = p
            {
                if let Some(nested) = literal_elems(x).filter(|n| n.len() >= inner.len()) {
                    self.literal_temps(inner, &nested, binds, out);
                    continue;
                }
            }
            let span = x.span;
            // `#d` names a temporary a pattern takes apart (`crate::ownership::shares`: it reads
            // parts of a `using` variable, which stays whole); one a name binds whole (`const
            // [n] = [m]`) is `#e`, so it moves its value as `const n = m` does (#3451).
            let whole = p.and_then(bound_name).is_some();
            let prefix = match p.and_then(bound_name) {
                Some(n) if self.f.assign_ends.contains_key(n) => ASSIGNED_LATER,
                _ if whole => "#e",
                _ => "#d",
            };
            let name = ident(&format!("{prefix}{}", self.f.locals.len()), span);
            let d = VarDecl {
                kind: VarKind::Const,
                pattern: pat(P::Ident(name.clone()), span),
                ty: None,
                init: Some(x.clone()),
                span,
                c_const: false,
                c_global: None,
            };
            self.var_decl(&d, span, out);
            if let Some(p) = p.filter(|p| !matches!(p.kind, P::Wildcard)) {
                // Read at the pattern: at the element's span, the read would share with the
                // element (soft moves go by span, `crate::ownership::shares`).
                let read = ident(&name.name, p.span);
                binds.push((p.clone(), mk(E::Ident(read), p.span)));
            }
        }
    }

    /// Does the temporary `tmp`, a `string`, hold a group of a match or an `s[i]` that may be missing?
    fn temp_may_be_missing(&mut self, tmp: &Expr) -> bool {
        let E::Ident(name) = &tmp.kind else {
            return false;
        };
        (self.lookup_local(&name.name, name.span)).is_some_and(|l| self.f.may_be_undefined(l))
    }

    /// `kind [p1, p2] = [e1, e2, …]` without a type annotation, element by element (module
    /// docs); `false` (nothing done) for any other declaration.
    pub(super) fn literal_pattern_decl(&mut self, v: &VarDecl, out: &mut Vec<hir::Stmt>) -> bool {
        // `const { r } = { r: this }` (`this_patterns`).
        if self.this_object_pattern_decl(v, out) {
            return true;
        }
        let (P::Array { elems, rest: None }, None, Some(init)) = (&v.pattern.kind, &v.ty, &v.init)
        else {
            return false;
        };
        let tuple_reads;
        let items = match literal_elems(init) {
            Some(items) => items,
            // `const c = [2, "y"] as const; [b, t] = c;`: `c[0]` as a `number`, `c[1]` as a
            // `string`, each read only as far as the pattern goes.
            None => match self.as_const_reads(init, elems) {
                Some(reads) if reads.len() >= elems.len() => {
                    tuple_reads = reads;
                    Cow::Borrowed(&tuple_reads[..elems.len()])
                }
                _ => return false,
            },
        };
        if items.len() < elems.len() || same_kind_literals(&items) {
            return false;
        }
        let mut binds = vec![];
        self.literal_temps(elems, &items, &mut binds, out);
        for (p, t) in binds {
            // Left out below or not, a default types the bindings under it as TypeScript does.
            self.note_defaulted_bindings(&p);
            // An element that cannot be `undefined` never takes its default (`[a, b = "d"] =
            // [1, "s"]`), which is then not evaluated.
            let p = match &p.kind {
                P::Default { pattern, .. }
                    if !self.temp_may_be_missing(&t)
                        && self.temp_ty(&t).is_some_and(|ty| {
                            !self.has_undefined(ty) && self.cx.dynamic(ty).is_none()
                        }) =>
                {
                    (**pattern).clone()
                }
                _ => p,
            };
            self.decl_with_defaults(v.kind, &p, t, out);
        }
        true
    }
}

impl FnCx<'_, '_> {
    /// `kind pattern = tmp` where the hidden temporary (or variable) `tmp` holds an `any`
    /// (module docs).
    pub(super) fn any_pattern_decls(
        &mut self,
        kind: VarKind,
        pattern: &ast::Pattern,
        tmp: &Expr,
        out: &mut Vec<hir::Stmt>,
    ) {
        self.read_pattern_decls(kind, pattern, tmp, true, out);
    }

    /// The arguments `x, n, proxied` of `anyElements` and `anyTake`: `proxied` tests for a proxy of
    /// an array, in a program with proxies, and `x` is what such a program walks in place of it
    /// ([`Self::proxy_iterable`]).
    pub(super) fn any_elements_args(&mut self, syn: &Synth, x: &Expr, n: usize) -> Vec<Expr> {
        if !self.uses_proxy() || self.cx.scopes[self.module].is_std {
            let proxied = syn.expr(E::Lit(ast::Lit::Bool(false)));
            return vec![x.clone(), syn.int(n), proxied];
        }
        let proxied = hooks::any_is_array_proxy(ty::Any::of(x.clone())).ast(syn.at);
        let held = ty::Any::of(x.clone());
        let walked = match self.proxy_iterable_counts(syn.at) {
            true => hooks::proxy_iterable(held).ast(syn.at),
            false => hooks::proxy_iterable_uncaught(held).ast(syn.at),
        };
        vec![walked, syn.int(n), proxied]
    }

    /// Before the hook call at `span` that takes an `any` apart by an array pattern: does the
    /// `TypeError` of a value that isn't iterable count as thrown here? It is never a compile
    /// error, as what a proxy's trap throws ([`Self::proxy_field_src`]): where a function type
    /// allows none (`rows.sort(([a], [b]) => a - b)`), it is uncaught.
    pub(super) fn pattern_errors_count(&mut self, span: Span) -> bool {
        let counts = self.proxy_errors_count();
        if counts {
            self.cx.fn_sites.proxy_fields = true;
            self.note_throwing(span);
        }
        counts
    }

    /// `const <elements> = Array.isArray(tmp) ? tmp : anyElements(tmp, n, proxied)` into `out`: what an array pattern of `n`
    /// elements reads by index from the `any` `tmp`, where that may hold a `Set`, a string or
    /// another iterable (std/lang/hooks/any_elements.velt). The name; `tmp` where the hook cannot
    /// be loaded, and in std, whose patterns take arrays apart.
    fn any_elements_local(
        &mut self,
        tmp: &Expr,
        n: usize,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) -> Expr {
        if self.cx.scopes[self.module].is_std {
            return tmp.clone();
        }
        let hook = match self.pattern_errors_count(span) {
            true => &HOOKS[ix::any_elements],
            false => &HOOKS[ix::any_elements_uncaught],
        };
        let Some(d) = self.cx.hook_fn(hook, span) else {
            return tmp.clone();
        };
        let syn = Synth::new(span, self.f.locals.len());
        let args = self.any_elements_args(&syn, tmp, n);
        let call = self.fn_call(d, hook.item, &[], &args, None, span);
        // An array, the usual value, without a call.
        let (read, b) = (self.expr(tmp, None, Want::Borrow), self.cx.ty.bool_);
        let is_array = self.intrinsic(hir::Intrinsic::AnyIsArray, vec![read], b, span);
        let array = self.expr(tmp, None, Want::Move);
        let ty = array.ty;
        let kind = hir::ExprKind::If {
            cond: Box::new(is_array),
            then: Box::new(array),
            els: Box::new(self.coerce(call, ty)),
        };
        let elements = self.mk(kind, ty, span);
        let name = format!("<elements@{}>", self.f.locals.len());
        self.hidden_local(syn.ident(&name), elements, false, out);
        syn.name(&name)
    }

    /// `kind pattern = tmp`, each element or property read from `tmp` (an index, a member, or
    /// `tmp[k]` for a computed key); `dynamic`: `tmp` is an `any` (module docs).
    fn read_pattern_decls(
        &mut self,
        kind: VarKind,
        pattern: &ast::Pattern,
        tmp: &Expr,
        dynamic: bool,
        out: &mut Vec<hir::Stmt>,
    ) {
        // An `any` that may hold a generator: read one element at a time (`any_take.rs`).
        if dynamic && self.any_take_decls(kind, pattern, tmp, out) {
            return;
        }
        let elements = match &pattern.kind {
            P::Array { elems, .. } if dynamic => {
                Some(self.any_elements_local(tmp, elems.len(), pattern.span, out))
            }
            _ => None,
        };
        let tmp = elements.as_ref().unwrap_or(tmp);
        let reads: Vec<(&ast::Pattern, Expr)> = match &pattern.kind {
            P::Array { elems, rest } => {
                if let Some(r) = rest {
                    let msg = "`...rest` of an `any` value is not supported yet; give the value an array type first";
                    self.unsupported_rest(kind, r, msg, out);
                }
                elems
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| !matches!(p.kind, P::Wildcard))
                    .map(|(k, p)| {
                        let at = mk(
                            E::Lit(ast::Lit::Int {
                                value: velt_common::U128::new(k as u128),
                                suffix: None,
                            }),
                            p.span,
                        );
                        let read = E::Index {
                            object: Box::new(tmp.clone()),
                            index: Box::new(at),
                            optional: false,
                            more: Vec::new(),
                        };
                        (p, mk(read, p.span))
                    })
                    .collect()
            }
            P::Object { fields, rest } => {
                if let Some(r) = rest.as_ref().filter(|_| !dynamic) {
                    let msg = "`...rest` next to a computed key is not supported yet";
                    self.unsupported_rest(kind, r, msg, out);
                }
                let mut reads = vec![];
                for (key, p) in fields {
                    reads.push((p, self.pattern_key_read(tmp, key)));
                }
                reads
            }
            _ => return,
        };
        for (p, read) in reads {
            let (p, value) = match &p.kind {
                P::Default { pattern, value } if !dynamic => {
                    let span = read.span;
                    let callee = mk(E::Ident(ident(crate::body::UNDEFINED_OR, span)), span);
                    let call = E::Call {
                        callee: Box::new(callee),
                        type_args: vec![],
                        args: vec![read, (**value).clone()],
                        optional: false,
                    };
                    (&**pattern, mk(call, span))
                }
                P::Default { pattern, value }
                    if !matches!(value.kind, E::Lit(ast::Lit::Undefined)) =>
                {
                    let span = read.span;
                    // Read once (a getter runs once, as in JavaScript).
                    let name = ident(&format!("#d{}", self.f.locals.len()), span);
                    let d = VarDecl {
                        kind: VarKind::Const,
                        pattern: pat(P::Ident(name.clone()), span),
                        ty: None,
                        init: Some(read),
                        span,
                        c_const: false,
                        c_global: None,
                    };
                    self.var_decl(&d, span, out);
                    let read = mk(E::Ident(name), span);
                    let test = mk(
                        E::Binary {
                            op: ast::BinaryOp::StrictEq,
                            lhs: Box::new(read.clone()),
                            rhs: Box::new(mk(E::Lit(ast::Lit::Undefined), span)),
                        },
                        span,
                    );
                    let d = super::pattern_defaults::as_any((**value).clone());
                    let cond = E::Cond {
                        cond: Box::new(test),
                        then: Box::new(d),
                        els: Box::new(read),
                    };
                    (&**pattern, mk(cond, span))
                }
                P::Default { pattern, .. } => (&**pattern, read),
                _ => (p, read),
            };
            self.decl_with_defaults(kind, p, value, out);
        }
        if let (
            true,
            P::Object {
                fields,
                rest: Some(r),
            },
        ) = (dynamic, &pattern.kind)
        {
            self.any_object_rest(kind, fields, r, tmp, out);
        }
    }

    /// `kind rest = …` of a pattern taking apart the `any` in `tmp`, after its properties are
    /// read: as in JavaScript, a new object of the own enumerable properties without the keys
    /// of `fields`, whose values are not read again (the hook `restAny`), an `any` as TypeScript
    /// types it. A value with no properties (`null`, `undefined`) stops with Node's `TypeError`.
    fn any_object_rest(
        &mut self,
        kind: VarKind,
        fields: &[(ast::Ident, ast::Pattern)],
        r: &ast::Ident,
        tmp: &Expr,
        out: &mut Vec<hir::Stmt>,
    ) {
        let call = self.any_rest_call(fields, r, tmp);
        self.decl_with_defaults(kind, &pat(P::Ident(r.clone()), r.span), call, out);
    }

    /// The read of the property `key` names from `tmp`: `tmp.name`, or `tmp[k]` for a computed
    /// key naming a variable (an error expression where the key was reported).
    pub(super) fn pattern_key_read(&mut self, tmp: &Expr, key: &ast::Ident) -> Expr {
        let read = match self.key_read(key) {
            KeyRead::Member(k) if k.name.starts_with('\u{FFFF}') && Self::computed(key) => {
                self.symbol_key_read(tmp, k, key)
            }
            KeyRead::Index(k) => E::Index {
                object: Box::new(tmp.clone()),
                index: Box::new(mk(E::Ident(k), key.span)),
                optional: false,
                more: Vec::new(),
            },
            KeyRead::Member(k) => E::Member {
                object: Box::new(tmp.clone()),
                prop: k,
                optional: false,
            },
            KeyRead::Reported => E::Ident(ident(crate::body::REPORTED, key.span)),
        };
        mk(read, key.span)
    }

    /// The read of the property the symbol constant in `key` (`[KEY]`) names, whose member is `k`:
    /// `tmp[KEY]`, as a record or a proxy has it by the symbol, not by its name. Of `null` and
    /// `undefined` the member, whose `TypeError` a `catch` takes; and of a constant with another type
    /// than `symbol` (`const KEY: any = …`), which is no such key.
    fn symbol_key_read(&mut self, tmp: &Expr, k: ast::Ident, key: &ast::Ident) -> E {
        let span = key.span;
        let member = E::Member {
            object: Box::new(tmp.clone()),
            prop: k,
            optional: false,
        };
        let constant = mk(
            E::Ident(ident(&key.name[1..key.name.len() - 1], span)),
            span,
        );
        let t = self.trial_expr(&constant).ty;
        if !matches!(self.cx.ty.kind(t), crate::hir::TyKind::Symbol) {
            return member;
        }
        let missing = E::Binary {
            op: ast::BinaryOp::Eq,
            lhs: Box::new(tmp.clone()),
            rhs: Box::new(mk(E::Lit(ast::Lit::Null), span)),
        };
        let read = E::Index {
            object: Box::new(tmp.clone()),
            index: Box::new(constant),
            optional: false,
            more: Vec::new(),
        };
        E::Cond {
            cond: Box::new(mk(missing, span)),
            then: Box::new(mk(member, span)),
            els: Box::new(mk(read, span)),
        }
    }

    /// The value of `...r` of an object pattern on the `any` in `tmp` (`any_object_rest`).
    pub(super) fn any_rest_call(
        &mut self,
        fields: &[(ast::Ident, ast::Pattern)],
        r: &ast::Ident,
        tmp: &Expr,
    ) -> Expr {
        let span = r.span;
        let any = |expr: Expr, array: bool| {
            let named = ast::TypeExpr {
                kind: ast::TypeExprKind::Named {
                    path: vec![ident("any", span)],
                    args: vec![],
                },
                span,
            };
            let ty = match array {
                true => ast::TypeExpr {
                    kind: ast::TypeExprKind::Array(Box::new(named)),
                    span,
                },
                false => named,
            };
            let expr = Box::new(expr);
            mk(
                E::Cast {
                    expr,
                    ty: Box::new(ty),
                },
                span,
            )
        };
        let mut taken = vec![];
        for (key, _) in fields {
            taken.push(match self.key_read(key) {
                KeyRead::Index(k) => any(mk(E::Ident(k), key.span), false),
                KeyRead::Member(k) => any(mk(E::Lit(ast::Lit::Str(k.name)), key.span), false),
                KeyRead::Reported => continue,
            });
        }
        // The names of those taken, a symbol's among them (`REST_SYMBOLS`).
        let names: Vec<Expr> = (fields.iter())
            .filter_map(|(key, _)| match self.key_read(key) {
                KeyRead::Member(k) => Some(mk(E::Lit(ast::Lit::Str(k.name)), key.span)),
                _ => None,
            })
            .collect();
        let taken = ty::Any::of(any(mk(E::Array(taken), span), true));
        let call = match self.uses_proxy() {
            true => hooks::rest_any_proxy(ty::Any::of(tmp.clone()), taken),
            false => hooks::rest_any(ty::Any::of(tmp.clone()), taken),
        };
        // The keys and values are read through the value's descriptor.
        self.note_dyn_members();
        let call = call.ast(span);
        if !self.uses_proxy() {
            return call;
        }
        let callee = mk(E::Ident(ident(crate::body::REST_SYMBOLS, span)), span);
        let args = [call, tmp.clone()].into_iter().chain(names).collect();
        let call = E::Call {
            callee: Box::new(callee),
            type_args: vec![],
            args,
            optional: false,
        };
        mk(call, span)
    }
}

/// How an object pattern reads the property its key names.
enum KeyRead {
    /// `tmp.name` (a plain key, or a computed key naming a module constant).
    Member(ast::Ident),
    /// `tmp[k]` (a computed key naming a variable).
    Index(ast::Ident),
    /// Already reported: the binding is an error.
    Reported,
}

impl FnCx<'_, '_> {
    /// The reads of the elements of the literal of literals of different types `as const` that
    /// the `const` variable `c` holds (`Frame::as_const_tuples`): a local of this function or an
    /// enclosing one, or a module constant. Each element is read from the array, as its
    /// literal's type (`c[0] as unknown as number`): the array may have been written through a
    /// cast, so a value that is no longer of that type stops with a `TypeError`. A hole of
    /// `pattern` checks nothing: its position stands for the literal itself, which
    /// is evaluated and dropped.
    fn as_const_reads(&mut self, init: &Expr, pattern: &[ast::Pattern]) -> Option<Vec<Expr>> {
        let mut e = init;
        while let E::Paren(x) = &e.kind {
            e = x;
        }
        let E::Ident(name) = &e.kind else {
            return None;
        };
        let elems = match self.local_as_const_tuple(&name.name) {
            Some(local) => local?.to_vec(),
            None => {
                let d = match self.cx.lookup_item(self.module, &name.name) {
                    Some(crate::ctx::Item::Def(d)) => d,
                    _ => return None,
                };
                let init = self.cx.global(d).filter(|g| !g.mutable)?.src.init?;
                match &init.kind {
                    E::Cast { expr, ty } if super::expr::member::is_as_const(ty) => {
                        super::readonly_arrays::as_const_tuple(expr)?
                    }
                    _ => return None,
                }
            }
        };
        let span = e.span;
        let named = |n: &str| ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![ident(n, span)],
                args: vec![],
            },
            span,
        };
        let cast = |expr: Expr, ty: ast::TypeExpr| {
            mk(
                E::Cast {
                    expr: Box::new(expr),
                    ty: Box::new(ty),
                },
                span,
            )
        };
        elems
            .iter()
            .enumerate()
            .map(|(k, x)| {
                let ty = super::readonly_arrays::literal_type(x)?;
                if pattern.get(k).is_none_or(|p| matches!(p.kind, P::Wildcard)) {
                    return Some(x.clone());
                }
                let read = mk(
                    E::Index {
                        object: Box::new(e.clone()),
                        index: Box::new(mk(
                            E::Lit(ast::Lit::Int {
                                value: velt_common::U128::new(k as u128),
                                suffix: None,
                            }),
                            span,
                        )),
                        optional: false,
                        more: Vec::new(),
                    },
                    span,
                );
                Some(cast(cast(read, named("unknown")), named(ty)))
            })
            .collect()
    }

    /// How the object pattern key `key` reads its property: a computed key `[k]` naming a
    /// variable (a local, an outer function's, a module variable that is not a key the
    /// compiler knows) reads `tmp[k]`; one naming a module constant holding a string or a
    /// symbol reads that member.
    fn key_read(&mut self, key: &ast::Ident) -> KeyRead {
        if key.name == velt_syntax::REPORTED_KEY {
            return KeyRead::Reported;
        }
        if !crate::symbols::is_computed_key(key) {
            return KeyRead::Member(key.clone());
        }
        let inner = key.name[1..key.name.len() - 1].to_string();
        if self.local_hides(&inner) {
            return KeyRead::Index(ident(&inner, key.span));
        }
        let global = matches!(self.cx.lookup_item(self.module, &inner),
            Some(crate::ctx::Item::Def(d)) if matches!(self.cx.info[d.0 as usize], crate::defs::DefInfo::Global(_)));
        match self.cx.resolve_key(self.module, key) {
            Ok(name) => KeyRead::Member(ident(&name, key.span)),
            Err(_) if global => KeyRead::Index(ident(&inner, key.span)),
            Err(_) => {
                self.cx.bad_key(&key.name, &inner, key.span);
                KeyRead::Reported
            }
        }
    }

    /// Is `key` a computed key (or one the parser reported)?
    fn computed(key: &ast::Ident) -> bool {
        key.name == velt_syntax::REPORTED_KEY || crate::symbols::is_computed_key(key)
    }

    /// `...rest` that is not supported here: reported, and declared as an error so its uses say
    /// nothing more.
    pub(super) fn unsupported_rest(
        &mut self,
        kind: VarKind,
        r: &ast::Ident,
        msg: &str,
        out: &mut Vec<hir::Stmt>,
    ) {
        self.cx.err(msg, r.span);
        let reported = mk(E::Ident(ident(crate::body::REPORTED, r.span)), r.span);
        self.decl_with_defaults(kind, &pat(P::Ident(r.clone()), r.span), reported, out);
    }

    /// `kind { [k]: v, … } = init` with a computed key (module docs); `false` (nothing done)
    /// for any other declaration.
    pub(super) fn computed_key_decl(&mut self, v: &VarDecl, out: &mut Vec<hir::Stmt>) -> bool {
        let (P::Object { fields, .. }, Some(init)) = (&v.pattern.kind, &v.init) else {
            return false;
        };
        if !fields.iter().any(|(k, _)| Self::computed(k)) {
            return false;
        }
        let span = init.span;
        let name = ident(&format!("#d{}", self.f.locals.len()), span);
        let d = VarDecl {
            kind: VarKind::Const,
            pattern: pat(P::Ident(name.clone()), span),
            ty: v.ty.clone(),
            init: Some(init.clone()),
            span,
            c_const: false,
            c_global: None,
        };
        self.var_decl(&d, span, out);
        let tmp = mk(E::Ident(name), span);
        let dynamic = self.temp_ty(&tmp).and_then(|t| self.cx.dynamic(t)) == Some(Dynamic::Any);
        self.read_pattern_decls(v.kind, &v.pattern, &tmp, dynamic, out);
        true
    }
}
