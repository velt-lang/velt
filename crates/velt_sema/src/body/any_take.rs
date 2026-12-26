//! An array pattern taking apart an `any` that may hold a generator (#4466): the elements are
//! read one at a time through std's `AnyTake` (std/lang/hooks/any_generators.velt), each bound (its
//! default, nested pattern or assignment target run) before the next is read, the generator is
//! closed after the last element, and an element that throws closes it before its error leaves,
//! as JavaScript's destructuring does. Anything else is read by index (`src[k]`) from what
//! `anyElements` gives for it (std/lang/hooks/any_elements.velt).
//!
//! ```text
//! const [a = d, [b], c] = v;   →
//! const <take> = anyTake(v, 3, <proxied>);
//! let <a>: any = undefined; let <b>: any = undefined; let <c>: any = undefined;
//! try {
//!   const <d> = <take>.gen ? <take>.next() : <take>.src[0];
//!   <a> = <d> === undefined ? (d as any) : <d>;
//!   const <v> = <take>.gen ? <take>.next() : <take>.src[1];
//!   const <inner> = <take>.of(<v>, 1, <proxied>);
//!   try { <b> = <inner>.gen ? <inner>.next() : <inner>.src[0]; }
//!   catch (<e>) { <inner>.abort(); throw <e>; }
//!   <inner>.close();
//!   <c> = <take>.gen ? <take>.next() : <take>.src[2];
//! } catch (<e>) { <take>.abort(); throw <e>; }
//! <take>.close();
//! const a = <a>; const b = <b>; const c = <c>;
//! ```
//!
//! A `let` declares its bindings before the `try` and assigns them there; a `const`'s
//! are assigned hidden variables declared before the `try` and declared after it, so they stay
//! in the declaration's scope (where a default may read one before it, `[a, b = a]`, each is
//! also declared in the `try` once assigned); a destructuring assignment assigns its places instead
//! (`expr/assign_pattern.rs`, [`super::frame`]'s `any_places`). The `try` has no `finally`, so
//! the pattern is allowed in a generator; one whose body throws nothing has no handler
//! (`using_tries`). A hole reads a value from a generator too. Only a program that may hold a
//! generator as `any` takes this way (`throws/any_generators.rs`); a pattern with an array
//! `...rest` (not supported through `any`) is read by index and reported there.

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_syntax::ast::{self, Expr, ExprKind as E, PatternKind as P, VarKind};

use super::consume::Synth;
use super::FnCx;
use crate::hir;

/// The lowering of one pattern: its synthetic nodes and the hidden names it makes.
struct Take {
    syn: Synth,
    /// The hidden names made so far.
    n: usize,
    /// What makes this pattern's hidden names unique in the function.
    base: usize,
    /// The names the declaration binds, each with the variable assigned in its turn: the binding
    /// itself where it is declared before the `try` (`direct`), else a hidden one.
    bound: Vec<(ast::Ident, String)>,
    /// The declaration's kind, and whether a default may read a binding before it (the pattern
    /// has one): a `const`'s binding is then declared in the `try` too, after its hidden variable
    /// is assigned, so a later default (or a closure in it) reads it by its name; it never
    /// changes, so that copy is the binding's value.
    kind: VarKind,
    defaults: bool,
    /// A `let`: each binding is declared before the `try` under its own name and
    /// assigned there, so a closure in a default reads and writes the one binding.
    direct: bool,
    /// The method that reads a nested pattern: `of`, or `ofUncaught` where a `TypeError` has
    /// nowhere to go ([`FnCx::pattern_errors_count`]).
    of: &'static str,
}

impl Take {
    fn fresh(&mut self, what: &str) -> String {
        self.n += 1;
        format!("<{what} {}#{}>", self.base, self.n)
    }

    fn decl(
        &self,
        kind: VarKind,
        pattern: ast::Pattern,
        ty: Option<ast::TypeExpr>,
        init: Expr,
    ) -> ast::Stmt {
        self.syn.stmt(ast::StmtKind::Var(ast::VarDecl {
            kind,
            pattern,
            ty,
            init: Some(init),
            span: self.syn.at,
            c_const: false,
            c_global: None,
        }))
    }

    fn assign(&self, target: Expr, value: Expr) -> ast::Stmt {
        self.syn.expr_stmt(self.syn.expr(E::Assign {
            op: None,
            target: Box::new(target),
            value: Box::new(value),
        }))
    }

    /// `e as any`.
    fn as_any(&self, e: Expr) -> Expr {
        let span = e.span;
        let mut ty = self.syn.named_type("any");
        ty.span = span;
        Expr {
            id: ast::NodeId(u32::MAX),
            kind: E::Cast {
                expr: Box::new(e),
                ty,
            },
            span,
        }
    }

    /// Element `k`'s read through `take`: `take.gen ? take.next() : take.src[k]`.
    fn read(&self, take: &str, k: usize) -> Expr {
        let s = &self.syn;
        let indexed = s.expr(E::Index {
            object: Box::new(s.member(s.name(take), "src")),
            index: Box::new(s.int(k)),
            more: vec![],
            optional: false,
        });
        s.expr(E::Cond {
            cond: Box::new(s.member(s.name(take), "gen")),
            then: Box::new(s.method(s.name(take), "next", vec![])),
            els: Box::new(indexed),
        })
    }

    /// `try { body } catch (<e>) { take.abort(); throw <e>; }` then `take.close();`.
    fn guarded(&mut self, take: &str, body: Vec<ast::Stmt>, out: &mut Vec<ast::Stmt>) {
        let e = self.fresh("error");
        let s = &self.syn;
        let handler = s.block(vec![
            s.expr_stmt(s.method(s.name(take), "abort", vec![])),
            s.stmt(ast::StmtKind::Throw(s.name(&e))),
        ]);
        out.push(s.stmt(ast::StmtKind::Try {
            body: s.block(body),
            catch: Some((Some(s.ident_pat(&e)), handler)),
            finally: None,
        }));
        out.push(s.expr_stmt(s.method(s.name(take), "close", vec![])));
    }
}

/// The pattern binding the name `x`.
fn binding(x: &ast::Ident) -> ast::Pattern {
    ast::Pattern {
        id: ast::NodeId(u32::MAX),
        kind: P::Ident(x.clone()),
        span: x.span,
    }
}

/// Has `p` a default other than `undefined` (which a destructuring assignment's places have,
/// applying their own) anywhere?
fn has_default(p: &ast::Pattern) -> bool {
    match &p.kind {
        P::Default { pattern, value } => {
            !matches!(value.kind, E::Lit(ast::Lit::Undefined)) || has_default(pattern)
        }
        P::Array { elems, .. } => elems.iter().any(has_default),
        P::Object { fields, .. } => fields.iter().any(|(_, p)| has_default(p)),
        P::Ident(_) | P::Wildcard => false,
    }
}

/// Does `p` have a `...rest` of an array pattern anywhere?
fn has_array_rest(p: &ast::Pattern) -> bool {
    match &p.kind {
        P::Array { elems, rest } => rest.is_some() || elems.iter().any(has_array_rest),
        P::Object { fields, .. } => fields.iter().any(|(_, p)| has_array_rest(p)),
        P::Default { pattern, .. } => has_array_rest(pattern),
        P::Ident(_) | P::Wildcard => false,
    }
}

impl FnCx<'_, '_> {
    /// An array pattern takes an `any` apart here.
    fn note_any_iterated(&mut self) {
        if !self.cx.scopes[self.module].is_std {
            self.cx.method_facts.any_iterated = true;
        }
    }

    /// Does an array pattern on an `any` read its elements by index: no `any` of the program may
    /// hold a generator?
    pub(super) fn any_read_by_index(&mut self) -> bool {
        self.note_any_iterated();
        !self.cx.any_patterns_take()
    }

    /// `kind pattern = tmp`, an array pattern on the `any` in `tmp`, read one element at a time
    /// (module docs); `false` where it is read by index instead (nothing emitted).
    pub(super) fn any_take_decls(
        &mut self,
        kind: VarKind,
        pattern: &ast::Pattern,
        tmp: &Expr,
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        let P::Array { elems, .. } = &pattern.kind else {
            return false;
        };
        if has_array_rest(pattern) {
            self.note_any_iterated();
            return false;
        }
        if self.any_read_by_index() {
            return false;
        }
        let span = pattern.span;
        let counts = self.pattern_errors_count(span);
        let hook = match counts {
            true => &HOOKS[ix::any_take],
            false => &HOOKS[ix::any_take_uncaught],
        };
        let Some(d) = self.cx.hook_fn(hook, span) else {
            return false;
        };
        let base = self.f.locals.len();
        let args = self.any_elements_args(&Synth::new(span, base), tmp, elems.len());
        let call = self.fn_call(d, hook.item, &[], &args, None, span);
        let mut t = Take {
            syn: Synth::new(span, base),
            n: 0,
            base,
            bound: vec![],
            kind,
            defaults: has_default(pattern),
            direct: kind == VarKind::Let,
            of: if counts { "of" } else { "ofUncaught" },
        };
        let take = t.fresh("take");
        self.hidden_local(t.syn.ident(&take), call, false, out);
        let mut body = vec![];
        self.take_elems(&mut t, &take, elems, &mut body);
        let mut stmts = vec![];
        for (name, h) in &t.bound {
            let undefined = t.syn.expr(E::Lit(ast::Lit::Undefined));
            let any = Some(t.syn.named_type("any"));
            stmts.push(match t.direct {
                true => t.decl(kind, binding(name), any, undefined),
                false => t.decl(VarKind::Let, t.syn.ident_pat(h), any, undefined),
            });
        }
        t.guarded(&take, body, &mut stmts);
        for (name, h) in t.bound.iter().filter(|_| !t.direct) {
            stmts.push(t.decl(kind, binding(name), None, t.syn.name(h)));
        }
        // Each `try` here: no handler where its body throws nothing.
        self.f.using_tries.push(t.syn.at);
        for s in &stmts {
            self.stmt(s, out);
        }
        self.remember_elems(tmp, elems);
        true
    }

    /// The names a declaration bound to the elements `elems` of what `tmp` holds, a result of an
    /// overloaded function, remember what these are of the first signature's result, as `tmp[k]`
    /// does (`expr/overload_parts.rs`).
    fn remember_elems(&mut self, tmp: &Expr, elems: &[ast::Pattern]) {
        let E::Ident(whole) = &tmp.kind else { return };
        let Some(whole) = self.lookup_local(&whole.name, tmp.span) else {
            return;
        };
        for (k, p) in elems.iter().enumerate() {
            let P::Ident(x) = &p.kind else { continue };
            let ty = self.f.locals[whole.0 as usize].ty;
            let (Some(part), Some(l)) = (
                self.overload_elem(ty, k, x.span),
                self.lookup_local(&x.name, x.span),
            ) else {
                continue;
            };
            self.f.locals[l.0 as usize].ty = part;
        }
    }

    /// The elements `elems` of an array pattern read through `take`, in order, into `out`.
    fn take_elems(
        &mut self,
        t: &mut Take,
        take: &str,
        elems: &[ast::Pattern],
        out: &mut Vec<ast::Stmt>,
    ) {
        for (k, p) in elems.iter().enumerate() {
            match &p.kind {
                // A hole reads a generator's value too.
                P::Wildcard => {
                    let s = &t.syn;
                    let next = s.expr_stmt(s.method(s.name(take), "next", vec![]));
                    out.push(s.stmt(ast::StmtKind::If {
                        cond: s.member(s.name(take), "gen"),
                        then: s.block(vec![next]),
                        els: None,
                    }));
                }
                _ => {
                    let read = t.read(take, k);
                    self.take_bind(t, take, p, read, out);
                }
            }
        }
    }

    /// Pattern `p` bound to `src`, an `any`, into `out`; `take` reads the enclosing array
    /// pattern (its `of` makes a nested one's reads).
    fn take_bind(
        &mut self,
        t: &mut Take,
        take: &str,
        p: &ast::Pattern,
        src: Expr,
        out: &mut Vec<ast::Stmt>,
    ) {
        match &p.kind {
            P::Ident(x) => match self.f.any_places.get(&x.name).cloned() {
                // A destructuring assignment's place, with its default.
                Some((place, default)) => {
                    let value = match default {
                        Some(d) => t
                            .syn
                            .call(t.syn.name(crate::body::UNDEFINED_OR), vec![src, d]),
                        None => src,
                    };
                    out.push(t.assign(place, value));
                }
                None if t.direct => {
                    t.bound.push((x.clone(), x.name.clone()));
                    out.push(t.assign(t.syn.name(&x.name), src));
                }
                None => {
                    let h = t.fresh("bound");
                    t.bound.push((x.clone(), h.clone()));
                    out.push(t.assign(t.syn.name(&h), src));
                    if t.defaults {
                        out.push(t.decl(t.kind, binding(x), None, t.syn.name(&h)));
                    }
                }
            },
            P::Wildcard => out.push(t.syn.expr_stmt(src)),
            // A destructuring assignment's place applies its own default (above).
            P::Default { pattern, value } if matches!(value.kind, E::Lit(ast::Lit::Undefined)) => {
                self.take_bind(t, take, pattern, src, out);
            }
            P::Default { pattern, value } => {
                // Read once; the default runs only where the value is `undefined`.
                self.note_defaulted_bindings(p);
                let d = t.fresh("value");
                out.push(t.decl(VarKind::Const, t.syn.ident_pat(&d), None, src));
                let test = t.syn.binary(
                    ast::BinaryOp::StrictEq,
                    t.syn.name(&d),
                    t.syn.expr(E::Lit(ast::Lit::Undefined)),
                );
                let value = t.syn.expr(E::Cond {
                    cond: Box::new(test),
                    then: Box::new(t.as_any((**value).clone())),
                    els: Box::new(t.syn.name(&d)),
                });
                self.take_bind(t, take, pattern, value, out);
            }
            P::Array { elems, .. } => {
                // The element first: the read may advance `take`, which `of` borrows.
                let v = t.fresh("value");
                out.push(t.decl(VarKind::Const, t.syn.ident_pat(&v), None, src));
                let inner = t.fresh("take");
                let args = self.any_elements_args(&t.syn, &t.syn.name(&v), elems.len());
                let of = t.syn.method(t.syn.name(take), t.of, args);
                out.push(t.decl(VarKind::Const, t.syn.ident_pat(&inner), None, of));
                let mut body = vec![];
                let before = t.bound.len();
                self.take_elems(t, &inner, elems, &mut body);
                t.guarded(&inner, body, out);
                // Its bindings, declared in its `try`, again for the defaults after it.
                if t.defaults && !t.direct {
                    for (x, h) in &t.bound[before..] {
                        out.push(t.decl(t.kind, binding(x), None, t.syn.name(h)));
                    }
                }
            }
            P::Object { fields, rest } => {
                let o = t.fresh("object");
                out.push(t.decl(VarKind::Const, t.syn.ident_pat(&o), None, src));
                let object = t.syn.name(&o);
                for (key, fp) in fields {
                    let read = self.pattern_key_read(&object, key);
                    self.take_bind(t, take, fp, read, out);
                }
                if let Some(r) = rest {
                    let call = self.any_rest_call(fields, r, &object);
                    let rp = ast::Pattern {
                        id: ast::NodeId(u32::MAX),
                        kind: P::Ident(r.clone()),
                        span: r.span,
                    };
                    self.take_bind(t, take, &rp, call, out);
                }
            }
        }
    }
}
