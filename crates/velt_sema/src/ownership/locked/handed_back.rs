//! An outside object that goes into the locked value through a call which only hands it back (`v.head = same(mine);`,
//! `const own = () => mine; v.nodes.push(own());`): the value gets a copy, as of a variable stored by its name
//! (`super::later`), and a later use of the variable is warned about.
//!
//! Followed are function values whose closures are known, functions and methods of the program by what their bodies
//! return, and the sides of a choice. Nothing is said of what a body takes out of an object or a list, or of a local
//! variable it gives.

use super::later::Stored;
use super::regions::Regions;
use super::stores::{std_def, unshared};
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, LocalId};

/// So many calls within one another are followed, and so many for one value.
const MAX_DEPTH: u32 = 6;
const MAX_CALLS: u32 = 64;

/// A body whose results are looked at, with what its parameters are given.
struct Frame<'a> {
    body: DefId,
    params: Vec<LocalId>,
    args: &'a [Expr],
    /// Where the arguments are written.
    from: Option<&'a Frame<'a>>,
}

/// What a value may be.
#[derive(Default)]
struct Given {
    /// Captured variables of the callback.
    vars: Vec<LocalId>,
    /// Something else too.
    other: bool,
    calls: u32,
}

impl Regions {
    /// The captured variables that the value of `e`, in body `d`, may be where `e` isn't one itself, and whether it is
    /// one of them for sure.
    pub(super) fn handed_back(&self, cx: &Ctx, d: DefId, e: &Expr) -> (Vec<LocalId>, Stored) {
        let here = Frame {
            body: d,
            params: vec![],
            args: &[],
            from: None,
        };
        let mut given = Given::default();
        self.given(cx, &here, e, 0, &mut given);
        let sure = !given.other && given.vars.len() == 1;
        let how = if sure {
            Stored::HandedBack
        } else {
            Stored::Perhaps
        };
        (given.vars, how)
    }

    fn given(&self, cx: &Ctx, at: &Frame, e: &Expr, depth: u32, out: &mut Given) {
        match &unshared(e).kind {
            E::Local(l, _) => {
                let n = at.params.iter().position(|p| p == l);
                if let (Some(a), Some(from)) = (n.and_then(|n| at.args.get(n)), at.from) {
                    return self.given(cx, from, a, depth, out);
                }
                match self.captured_var(at.body, *l) {
                    Some(v) if out.vars.contains(&v) => {}
                    Some(v) => out.vars.push(v),
                    None => out.other = true,
                }
            }
            E::WrapSome(x) | E::UnwrapSome(x, _) | E::Upcast(x) | E::Downcast(x) => {
                self.given(cx, at, x, depth, out);
            }
            E::If { then, els, .. } => {
                self.given(cx, at, then, depth, out);
                self.given(cx, at, els, depth, out);
            }
            E::Match { arms, .. } => {
                for a in arms {
                    self.given(cx, at, &a.body, depth, out);
                }
            }
            E::Block(b) => match &b.value {
                Some(x) => self.given(cx, at, x, depth, out),
                None => out.other = true,
            },
            E::Throw(_) => {}
            E::Call { callee, args } => {
                out.calls += 1;
                if depth >= MAX_DEPTH
                    || out.calls > MAX_CALLS
                    || !self.call_hands(cx, at, (callee, args), depth, out)
                {
                    out.other = true;
                }
            }
            _ => out.other = true,
        }
    }

    /// What the call of `callee` with `args` gives; false where it isn't known.
    fn call_hands(
        &self,
        cx: &Ctx,
        at: &Frame,
        (callee, args): (&Callee, &[Expr]),
        depth: u32,
        out: &mut Given,
    ) -> bool {
        let f = match callee {
            Callee::Def(g, _) => return self.fn_hands(cx, at, *g, args, depth, out),
            Callee::Indirect(f) => f,
            _ => return false,
        };
        let (Some(closures), Some(named)) = (self.closures.get(&f.span), self.named.get(&f.span))
        else {
            return false;
        };
        if !self.resolved.contains(&f.span) {
            return false;
        }
        for n in closures {
            let Some(results) = self.results.get(n) else {
                return false;
            };
            let inner = Frame {
                body: *n,
                params: self.params.get(n).cloned().unwrap_or_default(),
                args,
                from: Some(at),
            };
            for e in results.iter() {
                self.given(cx, &inner, e, depth + 1, out);
            }
        }
        named
            .iter()
            .all(|g| self.fn_hands(cx, at, *g, args, depth, out))
    }

    /// What the program's function `g` gives for `args`.
    fn fn_hands(
        &self,
        cx: &Ctx,
        at: &Frame,
        g: DefId,
        args: &[Expr],
        depth: u32,
        out: &mut Given,
    ) -> bool {
        let Some(Def::Fn(f)) = &cx.defs[g.0 as usize] else {
            return false;
        };
        if std_def(cx, g) || f.is_generator || f.is_async {
            return false;
        }
        let inner = Frame {
            body: g,
            params: f.params.iter().map(|p| p.local).collect(),
            args,
            from: Some(at),
        };
        for e in super::results(f) {
            self.given(cx, &inner, &e, depth + 1, out);
        }
        true
    }
}
