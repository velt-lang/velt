//! Which functions a check without a typed proxy's field errors turns them off in (#4396,
//! [`Ctx::without_proxy_fields`]). One rule, read off the program's syntax, so every way of
//! holding or passing a function is covered without a case for each:
//!
//! 1. The functions the check refused as values and traced (`FnCx::proxy_fn_refused`: a named
//!    function, a closure, a `const` or an alias holding one), and those whose written `throws`
//!    clause doesn't allow the error (`checks::check_all`), each with every function its body
//!    names, transitively.
//! 2. When a refused value was not traced to its function (a parameter, a `let`, a property, an
//!    element, a conditional, a call's result, or a closure refused inside its own check, as a
//!    wrapper `(a, b) => byRank(a, b)` is), or step 1 turns off nothing new: every function used
//!    as a value (named anywhere but as a callee, or a closure not held in a variable), again
//!    with every function those name, transitively.
//!
//! Only when that turns off nothing new either do the reads lose their errors everywhere.
//! A function called only by name keeps them (`read()` in a caller's `try`), unless a function
//! turned off names it outside a `try` with a `catch`. In a function turned off, a read inside a
//! `catch` of the function's own still counts (`FnCx::proxy_field_src`): its error goes to that
//! `catch`, not out of the function.
//!
//! Names are matched by text across the program's own modules: a name declared twice turns
//! off both, which keeps more of the old behaviour and is never a compile error.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

use crate::ctx::Ctx;

/// A function of the program: a declaration (its name's span), a method, or a closure (its
/// expression's span; a function expression has both).
pub(super) struct FnNode<'a> {
    pub spans: Vec<Span>,
    /// The name it is declared or held under (`function f`, `const f = () => …`, a method).
    pub name: Option<&'a str>,
    /// Every name its body mentions (identifiers and member names) outside a `try` with a
    /// `catch`.
    names: FxHashSet<&'a str>,
}

#[derive(Default)]
pub(super) struct Index<'a> {
    fns: Vec<FnNode<'a>>,
    /// `const f = <closure>`: the closure's span, and the name.
    held: FxHashMap<Span, &'a str>,
    /// How often each name is mentioned, and how often as a callee (`f(…)`, `o.f(…)`).
    uses: FxHashMap<&'a str, (u32, u32)>,
}

impl<'a> Index<'a> {
    /// The functions of the program's own modules.
    pub fn of(cx: &'a Ctx) -> Self {
        let mut ix = Index::default();
        for (i, m) in cx.modules.iter().enumerate() {
            if !m.is_std && !cx.is_generated_module(i) {
                visit::walk_module(&m.ast, &mut ix);
            }
        }
        ix
    }

    /// The spans of the functions `seed` takes and of those they name, transitively.
    pub fn grow(&self, seed: &dyn Fn(&FnNode) -> bool) -> FxHashSet<Span> {
        self.grow_through(seed, &|_| true)
    }

    /// [`Self::grow`], of the functions named only those `take` takes.
    pub fn grow_through(
        &self,
        seed: &dyn Fn(&FnNode) -> bool,
        take: &dyn Fn(&FnNode) -> bool,
    ) -> FxHashSet<Span> {
        let mut on: Vec<bool> = self.fns.iter().map(seed).collect();
        loop {
            let named: FxHashSet<&str> = (self.fns.iter().zip(&on))
                .filter(|(_, on)| **on)
                .flat_map(|(f, _)| f.names.iter().copied())
                .collect();
            let mut more = false;
            for (f, on) in self.fns.iter().zip(on.iter_mut()) {
                if !*on && f.name.is_some_and(|n| named.contains(n)) && take(f) {
                    (*on, more) = (true, true);
                }
            }
            if !more {
                break;
            }
        }
        let spans = (self.fns.iter().zip(&on)).filter(|(_, on)| **on);
        spans.flat_map(|(f, _)| f.spans.clone()).collect()
    }

    /// Is `n` the name of something used as a value (named anywhere but as a callee)?
    pub fn is_value(&self, n: &str) -> bool {
        (self.uses.get(n)).is_some_and(|(all, called)| all > called)
    }
}

impl<'a> Visit<'a> for Index<'a> {
    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        self.fns.push(FnNode {
            spans: vec![sig.name.span],
            name: Some(sig.name.name.as_str()),
            names: Names::of(|n| visit::walk_block(body, n)),
        });
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        if let (ast::PatternKind::Ident(n), Some(init)) = (&v.pattern.kind, &v.init) {
            self.held.insert(unparen(init).span, n.name.as_str());
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            ast::ExprKind::Ident(i) => self.uses.entry(&i.name).or_default().0 += 1,
            ast::ExprKind::Member { prop, .. } => self.uses.entry(&prop.name).or_default().0 += 1,
            ast::ExprKind::Object(props) => {
                for p in props {
                    if let ast::ObjectProp::Shorthand(k) = p {
                        // `{ byRank }`: a value, never a callee.
                        self.uses.entry(&k.name).or_default().0 += 1;
                    }
                }
            }
            ast::ExprKind::Call { callee, .. } => match &unparen(callee).kind {
                ast::ExprKind::Ident(i) => self.uses.entry(&i.name).or_default().1 += 1,
                ast::ExprKind::Member { prop, .. } => {
                    self.uses.entry(&prop.name).or_default().1 += 1;
                }
                _ => {}
            },
            ast::ExprKind::Arrow { .. } | ast::ExprKind::Function(_) => {
                let names = Names::of(|n| visit::walk_expr(e, n));
                let mut spans = vec![e.span];
                if let ast::ExprKind::Function(f) = &e.kind {
                    spans.push(f.sig.name.span);
                }
                self.fns.push(FnNode {
                    spans,
                    name: self.held.get(&e.span).copied(),
                    names,
                });
            }
            _ => {}
        }
    }
}

/// Every name an expression or block mentions: identifiers, member names, object shorthands.
/// Not those in the body of a `try` with a `catch`, which takes what they throw.
#[derive(Default)]
pub(super) struct Names<'a> {
    seen: Vec<(&'a str, Span)>,
    caught: Vec<Span>,
}

impl<'a> Names<'a> {
    pub fn of(walk: impl FnOnce(&mut Self)) -> FxHashSet<&'a str> {
        let mut n = Names::default();
        walk(&mut n);
        let inside = |s: Span| n.caught.iter().any(|c| c.lo <= s.lo && s.hi <= c.hi);
        n.seen
            .iter()
            .filter(|(_, s)| !inside(*s))
            .map(|(n, _)| *n)
            .collect()
    }
}

impl<'a> Visit<'a> for Names<'a> {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        if let ast::StmtKind::Try {
            body,
            catch: Some(_),
            ..
        } = &s.kind
        {
            self.caught.push(body.span);
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            ast::ExprKind::Ident(i) => self.seen.push((&i.name, i.span)),
            ast::ExprKind::Member { prop, .. } => self.seen.push((&prop.name, prop.span)),
            ast::ExprKind::Object(props) => {
                for p in props {
                    if let ast::ObjectProp::Shorthand(k) = p {
                        self.seen.push((&k.name, k.span));
                    }
                }
            }
            _ => {}
        }
    }
}

fn unparen(mut e: &ast::Expr) -> &ast::Expr {
    while let ast::ExprKind::Paren(x) = &e.kind {
        e = x;
    }
    e
}

impl Ctx<'_> {
    /// The functions (by declaration span) whose typed proxy field reads the next check turns
    /// off (module docs): `off` (turned off already) with `refused` (this check's refused
    /// values) and what they name, or, when `unknown` (a refused value not traced to its
    /// function) or that adds nothing, with every function used as a value too. `None` when
    /// neither adds a function to `off`.
    pub(super) fn proxy_fields_off_fns(
        &self,
        off: &FxHashSet<Span>,
        refused: &FxHashSet<Span>,
        unknown: bool,
    ) -> Option<FxHashSet<Span>> {
        let ix = Index::of(self);
        let grow = |seed: &dyn Fn(&FnNode) -> bool| -> FxHashSet<Span> {
            let mut out = ix.grow(seed);
            out.extend(off.iter().chain(refused).copied());
            out
        };
        let new = |s: &FxHashSet<Span>| s.iter().any(|x| !off.contains(x));
        let traced = grow(&|f| f.spans.iter().any(|s| refused.contains(s)));
        if !unknown && new(&traced) {
            return Some(traced);
        }
        let value = |n: &str| ix.is_value(n);
        let as_values =
            grow(&|f| f.spans.iter().any(|s| refused.contains(s)) || f.name.is_none_or(value));
        new(&as_values).then_some(as_values)
    }
}
