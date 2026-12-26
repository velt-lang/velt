//! Where in a body what E2 looks at runs (`super::worker_late`): a change, and the part after the
//! install.

use velt_common::Span;

use crate::hir::{Expr, FnDef, Stmt, StmtKind as S};
use crate::ownership::local_closures::walk::{self, Visit};

use super::worker_uses::{holds, runs_at};

/// Where in body `f` the change at `at` is made ([`runs_at`]): the last place, when a parameter's
/// default value is used by several calls. With the statement, when `at` isn't written in it.
pub(super) fn place(f: &FnDef, at: Span) -> (u32, Option<Span>) {
    struct At {
        at: Span,
        top: Span,
        stmt: Span,
        within: bool,
        found: Option<(u32, Option<Span>)>,
    }
    impl Visit for At {
        fn stmt(&mut self, s: &Stmt) {
            let (a, b) = (s.span, self.at);
            if holds(self.top, a) {
                self.stmt = a;
            }
            self.within |= a.file == b.file && a.lo <= b.lo && b.hi <= a.hi;
        }
        fn expr(&mut self, e: &Expr) {
            if e.span == self.at {
                let elsewhere = Some(self.stmt).filter(|s| !holds(*s, self.at));
                let runs = (runs_at(self.stmt, e.span), elsewhere);
                if self.found.is_none_or(|f| f.0 < runs.0) {
                    self.found = Some(runs);
                }
            }
        }
    }
    let mut v = At {
        at,
        top: Span::default(),
        stmt: Span::default(),
        within: false,
        found: None,
    };
    for s in &f.body.block.stmts {
        (v.top, v.stmt) = (s.span, s.span);
        walk::stmt(s, &mut v);
    }
    if let Some(e) = &f.body.block.value {
        (v.top, v.stmt) = (e.span, e.span);
        walk::expr(e, &mut v);
    }
    // One no expression is written at (a pattern's) runs where it is.
    v.found.unwrap_or(match v.within {
        true => (at.lo, None),
        false => (u32::MAX, None),
    })
}

/// Is the call at `span` written in `f`'s body?
pub(super) fn holds_call(f: &FnDef, span: Span) -> bool {
    struct In(Span, bool);
    impl Visit for In {
        fn expr(&mut self, e: &Expr) {
            self.1 |= e.span == self.0;
        }
    }
    let mut v = In(span, false);
    walk::block(&f.body.block, &mut v);
    v.1
}

/// Is `span` in a loop of `f`'s body (a `while`, `for` or `for…of`, at any depth)?
pub(super) fn in_loop(f: &FnDef, span: Span) -> bool {
    struct Loops(Vec<Span>);
    impl Visit for Loops {
        fn stmt(&mut self, s: &Stmt) {
            if let S::While { .. } | S::ForOf { .. } = s.kind {
                self.0.push(s.span);
            }
        }
    }
    let mut loops = Loops(vec![]);
    walk::block(&f.body.block, &mut loops);
    let holds = |s: &Span| s.file == span.file && s.lo <= span.lo && span.hi <= s.hi;
    loops.0.iter().any(holds)
}

/// The statements that hold a place.
struct Holding {
    span: Span,
    /// The statements that hold it, outermost first, each with whether it is a loop.
    stmts: Vec<(Span, bool)>,
}
impl Visit for Holding {
    fn stmt(&mut self, s: &Stmt) {
        let (a, b) = (s.span, self.span);
        if a.file == b.file && a.lo <= b.lo && b.hi <= a.hi {
            let looped = matches!(s.kind, S::While { .. } | S::ForOf { .. });
            self.stmts.push((a, looped));
        }
    }
}

/// Where the part of `f`'s body from `span` on starts: the innermost statement that holds `span`
/// (what a branch does before it runs before; `if (…) { fill(cache); serve(…) }`), or the
/// outermost loop that does, whose next turn runs all of it again; the body's tail, or its
/// start, when no statement holds it.
pub(super) fn statement_start(f: &FnDef, span: Span) -> u32 {
    let mut v = Holding {
        span,
        stmts: vec![],
    };
    walk::block(&f.body.block, &mut v);
    if let Some(l) = v.stmts.iter().find(|s| s.1) {
        return l.0.lo;
    }
    if let Some(s) = v.stmts.last() {
        return s.0.lo;
    }
    let holds = |s: Span| s.file == span.file && s.lo <= span.lo && span.hi <= s.hi;
    (f.body.block.value.iter().map(|v| v.span))
        .find(|&s| holds(s))
        .map_or(0, |s| s.lo)
}

/// Where the part of `f`'s body after the install that the place at `span` may lead to starts, for
/// a variable declared at `declared` (none: a parameter, or one captured): [`statement_start`],
/// but a loop that declares it too has a new one for each turn. `None`: it is declared after.
pub(super) fn start_after(f: &FnDef, span: Span, declared: Option<Span>) -> Option<u32> {
    let Some(d) = declared else {
        return Some(statement_start(f, span));
    };
    if d.file == span.file && d.lo >= span.hi {
        return None;
    }
    let mut v = Holding {
        span,
        stmts: vec![],
    };
    walk::block(&f.body.block, &mut v);
    if let Some(l) = v.stmts.iter().find(|s| s.1 && !holds(s.0, d)) {
        return Some(l.0.lo);
    }
    match v.stmts.last() {
        Some(s) => Some(s.0.lo),
        None => Some(statement_start(f, span)),
    }
}

/// Is a variable declared at `declared` a new one each time the place at `span` runs again in `f`'s
/// loops?
pub(super) fn new_each_turn(f: &FnDef, span: Span, declared: Span) -> bool {
    let mut v = Holding {
        span,
        stmts: vec![],
    };
    walk::block(&f.body.block, &mut v);
    (v.stmts.iter()).all(|s| !s.1 || holds(s.0, declared))
}
