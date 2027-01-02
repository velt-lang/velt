//! Whose is a value a `read` callback names: the code's outside every read, the reader's or the
//! store's, or not known here (`cond ? mine[0] : new Box()`)?
//!
//! What changes an object of the caller's counts as the caller (as_caller.rs), what changes a
//! reader's own as a reader, and an object outside the lock set doesn't say at run time which it
//! is. So where one is changed that isn't known, readers take turns (`Boxing::reads_mixed`), and
//! nothing counts as a reader. An object of the lock set tells by its count word (`LOCAL`).

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, Callee, DefId, ExprKind as K, LocalId, TyKind};

use crate::lower::{FnLower, LkMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::lower) enum Whose {
    /// Of the code outside every read.
    Callers,
    /// The reader's own, or the store's.
    Readers,
    Unknown,
}

/// Of one of two values. `None`: a value that holds nothing (`null`).
fn either(a: Option<Whose>, b: Option<Whose>) -> Option<Whose> {
    match (a, b) {
        (Some(a), Some(b)) if a != b => Some(Whose::Unknown),
        (a, b) => a.or(b),
    }
}

/// How many variables and expressions of a value are looked through.
const STEPS: u32 = 64;

/// What was asked on the way to an answer.
#[derive(Default)]
struct Asked {
    locals: FxHashSet<(LocalId, bool)>,
    steps: u32,
}

impl FnLower<'_, '_> {
    /// Whose is the value of `e`, in a `read` callback's code that knows its captures?
    pub(in crate::lower) fn whose(&mut self, e: &hir::Expr) -> Whose {
        if !self.own_captures {
            return Whose::Readers;
        }
        let found = self.whose_at(e, false, &mut Asked::default());
        found.unwrap_or(Whose::Readers)
    }

    /// Is `e` an object outside the lock set that the callback can't tell whose it is?
    pub(in crate::lower) fn unknown_outside(&mut self, e: &hir::Expr) -> bool {
        let t = self.sub(e.ty);
        self.own_captures && self.untold(t) && self.whose(e) == Whose::Unknown
    }

    /// May a value of type `ty` be an object that doesn't tell at run time who made it?
    pub(in crate::lower) fn untold(&mut self, ty: hir::TyId) -> bool {
        (self.cx.reaches_lock_set(ty) || self.cx.is_dynamic(ty)) && self.lock_ref(ty).is_none()
    }

    /// `part`: of what is read from it, which a new object of the reader's may have from either.
    fn whose_at(&mut self, e: &hir::Expr, part: bool, asked: &mut Asked) -> Option<Whose> {
        let t = self.sub(e.ty);
        if !self.cx.reaches_lock_set(t) && !self.cx.is_dynamic(t) {
            return None;
        }
        asked.steps += 1;
        if asked.steps > STEPS {
            return Some(Whose::Unknown);
        }
        if self.caller_object(e) {
            return Some(Whose::Callers);
        }
        match &e.kind {
            K::Lit(_) | K::ConstArray(_) | K::Throw(_) => None,
            K::Local(l, _) => self.whose_local(*l, part, asked),
            K::Field { base, .. } | K::Index { base, .. } => self.whose_at(base, true, asked),
            K::WrapSome(x)
            | K::UnwrapSome(x, _)
            | K::UnwrapVariant { expr: x, .. }
            | K::Upcast(x)
            | K::Downcast(x)
            | K::Cast(x)
            | K::Await(x)
            | K::ToDyn { expr: x, .. } => self.whose_at(x, part, asked),
            K::Assign { value, .. } => self.whose_at(value, part, asked),
            K::If { then, els, .. } => {
                let then = self.whose_at(then, part, asked);
                either(then, self.whose_at(els, part, asked))
            }
            K::Logical { lhs, rhs, .. } => {
                let lhs = self.whose_at(lhs, part, asked);
                either(lhs, self.whose_at(rhs, part, asked))
            }
            K::Block(b) => match &b.value {
                Some(v) => self.whose_at(v, part, asked),
                None => None,
            },
            K::Match { arms, .. } => arms
                .iter()
                .fold(None, |w, a| either(w, self.whose_at(&a.body, part, asked))),
            // A new object is the reader's; what it was made of stays whose it was.
            K::New { args: xs, .. } => match part {
                true => self.whose_all(xs, false, asked).map(|w| match w {
                    Whose::Readers => w,
                    _ => Whose::Unknown,
                }),
                false => Some(Whose::Readers),
            },
            K::AdtLit { fields: xs, .. }
            | K::Variant { args: xs, .. }
            | K::ArrayLit(xs)
            | K::Tuple(xs) => match part {
                true => self.whose_all(xs, false, asked),
                false => Some(Whose::Readers),
            },
            K::Closure(_) | K::FnRef(..) => Some(Whose::Readers),
            // What a function returns is of what it was given, or new.
            K::Call { callee, args } => {
                let given = self.whose_all(args, part, asked);
                let through = match callee {
                    Callee::Def(..) | Callee::Intrinsic(_) | Callee::ParamMethod { .. } => None,
                    Callee::Indirect(f) => self.whose_at(f, part, asked),
                    Callee::Virtual { .. } | Callee::Dyn { .. } => given,
                };
                match (through, given) {
                    (Some(Whose::Readers) | None, _) => given.or(Some(Whose::Readers)),
                    // It may make a new object there, or have one of the other kind.
                    _ => Some(Whose::Unknown),
                }
            }
            _ => Some(Whose::Unknown),
        }
    }

    fn whose_all(&mut self, xs: &[hir::Expr], part: bool, asked: &mut Asked) -> Option<Whose> {
        let mut all = None;
        for x in xs {
            if !self.gives_none_of_value(x) {
                all = either(all, self.whose_at(x, part, asked));
            }
        }
        all
    }

    /// Of a variable that isn't the caller's as a whole: of each value it is given.
    fn whose_local(&mut self, l: LocalId, part: bool, asked: &mut Asked) -> Option<Whose> {
        if !asked.locals.insert((l, part)) {
            return None;
        }
        let Some(hir::Def::Fn(f)) = self.cx.cur_def.map(|d| self.cx.hir.def(d)) else {
            return Some(Whose::Unknown);
        };
        // The store, and what a reader gives a closure of its own (`gives` asks that).
        if f.params.iter().any(|p| p.local == l) {
            return Some(Whose::Readers);
        }
        let (given, in_closure) = self.values_given(l);
        let mut all = in_closure.then_some(Whose::Unknown);
        for (e, of_part) in given {
            all = either(all, self.whose_at(e, part || of_part, asked));
        }
        // What was put into it since (`xs.push(mine[0])`).
        if part && self.body_changes(l) {
            return Some(Whose::Unknown);
        }
        all
    }

    /// A closure the callback makes: does it change an object outside the lock set that it has
    /// from a variable of the callback's, and that may be the caller's? (The closure's own code
    /// takes such a variable for a reader's.)
    pub(in crate::lower) fn closure_mixes(&mut self, def: DefId) -> bool {
        let f = self.cx.fn_def(def);
        let mut own = vec![];
        for c in &f.captures {
            let info = &self.info[c.outer.0 as usize];
            let e = hir::Expr {
                kind: K::Local(c.outer, hir::UseMode::Borrow),
                ty: info.ty,
                span: velt_common::Span::default(),
            };
            let t = self.sub(e.ty);
            let captured = match self.cx.cur_def.map(|d| self.cx.hir.def(d)) {
                Some(hir::Def::Fn(f)) => f.captures.iter().any(|o| o.inner == c.outer),
                _ => true,
            };
            if !captured && self.untold(t) && self.whose(&e) != Whose::Readers {
                own.push(c.outer);
            }
        }
        !own.is_empty() && (self.variables_changed(def).iter()).any(|l| own.contains(l))
    }

    /// Notes that readers take turns where a call of `def` changes an object outside the lock set among `args` that isn't known to be
    /// the caller's or the reader's. `before`: the arguments before them;
    /// `ret`: what it returns.
    pub(in crate::lower) fn note_unknown(
        &mut self,
        def: DefId,
        args: &[hir::Expr],
        (before, ret): (usize, hir::TyId),
    ) {
        if !self.own_captures || self.mode != LkMode::Read {
            return;
        }
        // A generator's code runs later, in steps, and the reader lets go of what it holds.
        let ret = match self.cx.kind(ret) {
            TyKind::Option(e, _) => e,
            _ => ret,
        };
        let steps = self.cx.fn_def(def).is_generator || self.cx.is_generator_obj(ret);
        let changes = (args.iter().enumerate()).any(|(i, a)| {
            let t = self.sub(a.ty);
            let may = match steps {
                true => self.untold(t) && self.whose(a) != Whose::Readers,
                false => self.unknown_outside(a),
            };
            may && self.cx.changes_arg(def, (before + i) as u32)
        });
        if changes {
            self.cx.facts.reads_mixed.set();
        }
    }

    /// Whose are `args`, of a `read` callback's call with a closure among them, which is given them
    /// or a part of them? `None`: a reader's, or there is no closure.
    pub(in crate::lower) fn gives(&mut self, args: &[hir::Expr]) -> Option<Whose> {
        if self.mode != LkMode::Read
            || !self.own_captures
            || !args.iter().any(|a| matches!(a.kind, K::Closure(_)))
        {
            return None;
        }
        let mut all = None;
        for a in args {
            if !matches!(a.kind, K::Closure(_)) && !self.gives_none_of_value(a) {
                all = either(all, self.whose_at(a, true, &mut Asked::default()));
            }
        }
        all.filter(|&w| w != Whose::Readers)
    }
}
