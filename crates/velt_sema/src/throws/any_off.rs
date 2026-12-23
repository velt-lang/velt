//! Where a check stops following the errors of calls through `any` (#5681).
//!
//! A check that follows them ([`super::any_calls`]) may have an error a check that doesn't has
//! not: a `throws` clause an `any` can't be told from (an object type, an array), or code that
//! doesn't compile with an `any` where it compiled with the error type found without them. The
//! program must compile, so the check is given up. It was then made without following those
//! errors at all, and no `catch` of the whole program took one.
//!
//! Now the calls the error comes from lose theirs, read off the program's syntax: those of the
//! function the error is in, or, for an error in a `catch` block, those of its `try` (and of a
//! callback in the block that the error is in), each with every function named there,
//! transitively. Such a call's error ends the process as uncaught where it is thrown, and the
//! rest of the program catches its own. A function named near such a place loses its errors for
//! every caller, those elsewhere too. When the check has errors again, the calls lose their
//! errors everywhere, as before.

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

use crate::ctx::Ctx;

/// A check with errors in more places than this isn't tried with the calls of each off: what
/// it reports is about the whole program, or the program's own mistakes.
const MOST_PLACES: usize = 12;

/// The calls through `any` whose errors the check doesn't follow.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AnyOff {
    /// Those in these functions, by the range of the whole function, but not those a `catch` of
    /// the function takes.
    pub(in crate::throws) fns: FxHashSet<Span>,
    /// Those in these `try` bodies.
    pub(in crate::throws) tries: FxHashSet<Span>,
}

impl AnyOff {
    pub(crate) fn is_empty(&self) -> bool {
        self.fns.is_empty() && self.tries.is_empty()
    }

    /// Is the call at `at` one of them? `caught`: a `catch` of the function it is in is around it.
    pub(crate) fn has(&self, at: Span, caught: bool) -> bool {
        let within = |s: &FxHashSet<Span>| s.iter().any(|&s| holds(s, at));
        !self.is_empty() && (!caught && within(&self.fns) || within(&self.tries))
    }
}

fn holds(outer: Span, at: Span) -> bool {
    outer.file == at.file && outer.lo <= at.lo && at.hi <= outer.hi
}

struct FnNode<'a> {
    at: Span,
    /// The name it is declared or held under (`function f`, `const f = () => …`, a method).
    name: Option<&'a str>,
    names: FxHashSet<&'a str>,
}

struct TryNode<'a> {
    body: Span,
    handler: Span,
    names: FxHashSet<&'a str>,
}

/// The functions and the `try` statements with a `catch` of the program.
#[derive(Default)]
struct Places<'a> {
    fns: Vec<FnNode<'a>>,
    tries: Vec<TryNode<'a>>,
    /// `const f = <closure>`: the closure's span, and the name.
    held: Vec<(Span, &'a str)>,
}

impl<'a> Visit<'a> for Places<'a> {
    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        self.fns.push(FnNode {
            at: Span {
                lo: sig.name.span.lo.min(body.span.lo),
                ..body.span
            },
            name: Some(sig.name.name.as_str()),
            names: Names::of(|n| visit::walk_block(body, n)),
        });
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        if let (ast::PatternKind::Ident(n), Some(init)) = (&v.pattern.kind, &v.init) {
            let mut init = init;
            while let ast::ExprKind::Paren(x) = &init.kind {
                init = x;
            }
            self.held.push((init.span, n.name.as_str()));
        }
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        if let ast::StmtKind::Try {
            body,
            catch: Some((_, handler)),
            ..
        } = &s.kind
        {
            self.tries.push(TryNode {
                body: body.span,
                handler: handler.span,
                names: Names::of(|n| visit::walk_block(body, n)),
            });
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        if matches!(
            e.kind,
            ast::ExprKind::Arrow { .. } | ast::ExprKind::Function(_)
        ) {
            let held = self.held.iter().rev().find(|(s, _)| *s == e.span);
            self.fns.push(FnNode {
                at: e.span,
                name: held.map(|(_, n)| *n),
                names: Names::of(|n| visit::walk_expr(e, n)),
            });
        }
    }
}

/// Every name a block or an expression mentions: identifiers, member names and shorthands.
#[derive(Default)]
struct Names<'a>(FxHashSet<&'a str>);

impl<'a> Names<'a> {
    fn of(walk: impl FnOnce(&mut Self)) -> FxHashSet<&'a str> {
        let mut n = Names::default();
        walk(&mut n);
        n.0
    }
}

impl<'a> Visit<'a> for Names<'a> {
    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            ast::ExprKind::Ident(i) => drop(self.0.insert(&i.name)),
            ast::ExprKind::Member { prop, .. } => drop(self.0.insert(&prop.name)),
            ast::ExprKind::Object(props) => {
                for p in props {
                    if let ast::ObjectProp::Shorthand(k) = p {
                        self.0.insert(&k.name);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Ctx<'_> {
    /// The calls through `any` the next check doesn't follow (module docs), for this check's
    /// errors and the functions whose clause can't take an `any` (`FnSites::any_refused`).
    /// `None`: all of them, as nothing narrower is known.
    pub(super) fn any_off_places(&self) -> Option<AnyOff> {
        // One try: a check with some of them off that still has errors gives up all.
        if !self.fn_sites.seeds.any_off.is_empty() {
            return None;
        }
        let errors = self.diags.iter().filter(|d| d.is_error());
        let at: FxHashSet<Span> = errors
            .filter_map(|d| d.labels.first().map(|l| l.span))
            .chain(self.fn_sites.any_refused.iter().copied())
            .collect();
        if at.is_empty() || at.len() > MOST_PLACES {
            return None;
        }
        let mut places = Places::default();
        for (i, m) in self.modules.iter().enumerate() {
            if !m.is_std && !self.is_generated_module(i) {
                visit::walk_module(&m.ast, &mut places);
            }
        }
        let size = |s: Span| s.hi - s.lo;
        let mut off = AnyOff::default();
        let mut named: Vec<&str> = vec![];
        for p in at {
            let of_fn = (places.fns.iter())
                .filter(|f| holds(f.at, p))
                .min_by_key(|f| size(f.at));
            // Every `catch` block it is in: a callback in one may use its variable too.
            let handled = places.tries.iter().filter(|t| holds(t.handler, p));
            let mut innermost: Option<Span> = None;
            for t in handled {
                off.tries.insert(t.body);
                named.extend(&t.names);
                if innermost.is_none_or(|h| size(t.handler) < size(h)) {
                    innermost = Some(t.handler);
                }
            }
            match of_fn {
                // Its own calls, unless the `catch` block is in it.
                Some(f) if innermost.is_none_or(|h| holds(h, f.at)) => {
                    off.fns.insert(f.at);
                    named.extend(&f.names);
                }
                // At the top of a module, in no function.
                None if innermost.is_none() => return None,
                _ => {}
            }
        }
        let mut seen: FxHashSet<&str> = FxHashSet::default();
        while let Some(n) = named.pop() {
            if !seen.insert(n) {
                continue;
            }
            for f in places.fns.iter().filter(|f| f.name == Some(n)) {
                if off.fns.insert(f.at) {
                    named.extend(&f.names);
                }
            }
        }
        Some(off)
    }
}
