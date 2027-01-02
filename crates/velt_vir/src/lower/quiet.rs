//! Quiet functions: a direct call to one needs no stabilized borrows (stabilize.rs), because
//! the callee cannot reach the counted objects a borrow goes through, nor replace or free
//! anything. That is what a runtime extern guarantees too (`Stabilize::No` in call.rs).
//!
//! A function is quiet when its body runs no user code and drops nothing it did not make: it
//! is not generic, a closure, async or a generator (a method is asked about at a direct call,
//! where its own body runs: `this.db.header(page)` borrows `this.db`); its statements are `let`s,
//! assignments, `if`, `while`, `return`, `break` and `continue`, and expressions; it only
//! assigns values that need no drop, to locals or through its params (elements and fields);
//! and it only calls quiet functions, `velt_simd_*` externs and intrinsics that run no user
//! code and are handed no place to modify or move. Anything else (`new`, closures, `await`,
//! `try`, `throw`, `for…of`, patterns, indirect, virtual and interface calls, module state,
//! though a named literal is no state) makes it not quiet, and so does a field read or write
//! on a type that may hold a typed proxy, and an element read or written, or the length asked, of an
//! array, tuple or record that may stand for one (proxy_typed.rs): it may run a `get` or `set` trap,
//! which is user code. Std's byte readers
//! and writers (`loadF64(this.buf.bytes, o)` in a typed array's element access) are quiet, so
//! the access counts no reference per element.
//!
//! A function is *quiet for borrows* ([`Quiet::Borrows`]) when the same holds while it can
//! still read through what it was lent, which allows two more things, so that a reader such as
//! a record decoder (`decodeHeader(this.db.data, …, this.types, this.offsets)`) borrows its
//! arguments for free too:
//! - `push` of a value that needs no drop onto an array it reaches from a param or local: it
//!   runs no user code and drops nothing, but may move the array's buffer, so a caller still
//!   shares a borrow of an element (an argument held in an array's buffer, `in_array_buffer`);
//! - a call of a function whose result is `never` (`corrupt("record header size")`) given only
//!   literals and quiet values that need no drop (so it is lent none of the borrows): whatever
//!   it runs (an error's constructor) runs after the last read through the borrows, since
//!   nothing after the call runs but the way out of every quiet caller (quiet functions have
//!   no `try`), which drops nothing that needs a drop. Not quiet in the strict sense: that call
//!   may write memory (view_unswitch/plain.rs relies on a quiet call not writing any).

#[path = "walk_args.rs"]
mod walk_args;

use velt_sema::hir::{self, DefId, ExprKind as H, StmtKind as S};

use super::Cx;

/// How quiet a function is asked to be (module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Quiet {
    /// Runs no user code and writes only through its params and locals.
    Strict,
    /// Runs no user code that could replace or free what it was lent while it reads through it.
    Borrows,
    /// `Borrows` where the arrays it is given are no views: reading one of them runs no trap.
    PlainArrays,
    /// `Strict` of a closure, which may read what it captured, and compare strings where they are
    /// (walk_args.rs). What it calls is asked whether it is `Strict`.
    Callback,
}

impl Quiet {
    /// Only what the callee may do while it reads through what it was lent?
    fn lends(self) -> bool {
        matches!(self, Quiet::Borrows | Quiet::PlainArrays)
    }

    /// What a function that one of this level calls is asked.
    fn of_called(self) -> Quiet {
        match self {
            Quiet::Callback => Quiet::Strict,
            q => q,
        }
    }
}

impl Cx<'_> {
    /// Is `def` a quiet function (module docs)?
    pub(super) fn quiet(&mut self, def: DefId) -> bool {
        self.quiet_as(def, Quiet::Strict)
    }

    /// Is `def` quiet for borrows (module docs)? A strictly quiet function is.
    pub(super) fn quiet_for_borrows(&mut self, def: DefId) -> bool {
        self.quiet_as(def, Quiet::Borrows)
    }

    /// Memoized. Functions that call each other in a circle are quiet when all of them are
    /// (cyclic.rs): what runs then is their bodies alone, again and again.
    pub(super) fn quiet_as(&mut self, def: DefId, level: Quiet) -> bool {
        // What the definition alone rules out is no question of its own.
        let may = matches!(self.hir.def(def), hir::Def::Fn(f)
            if f.generics == 0 && !f.is_async && !f.is_generator
                && (f.captures.is_empty() || level == Quiet::Callback));
        may && super::record::answer("quiet", (def, level as u32), |_| {
            self.find_quiet_as(def, level)
        })
    }

    fn find_quiet_as(&mut self, def: DefId, level: Quiet) -> bool {
        let hir::Def::Fn(f) = self.hir.def(def) else {
            return false;
        };
        if let Some(q) = self.quiet.begin((def, level)) {
            return q;
        }
        // A method is asked about only at a direct call (`call_def`), where its body is the one
        // that runs; `this` is a param like any other.
        let q = self.quiet_block(&f.body.block, level);
        self.quiet.end(q)
    }

    /// Are these statements and this value, the rest of a block, quiet?
    pub(super) fn quiet_rest(
        &mut self,
        stmts: &[hir::Stmt],
        value: Option<&hir::Expr>,
        level: Quiet,
    ) -> bool {
        stmts.iter().all(|s| self.quiet_stmt(s, level))
            && value.is_none_or(|v| self.quiet_expr(v, level))
    }

    /// May reading an element of the array, tuple or record `e` run a trap ([`Self::trapped_elements`])?
    fn traps_at(&self, e: &hir::Expr, level: Quiet) -> bool {
        // A quiet function's only arrays are those it is given (a `let` of one isn't quiet).
        let given = level == Quiet::PlainArrays
            && matches!(e.kind, H::Local(..))
            && matches!(self.raw_kind(e.ty), hir::TyKind::Array(_));
        !given && self.trapped_elements(e.ty)
    }

    fn quiet_block(&mut self, b: &hir::Block, level: Quiet) -> bool {
        b.stmts.iter().all(|s| self.quiet_stmt(s, level))
            && b.value.as_deref().is_none_or(|v| self.quiet_expr(v, level))
    }

    fn quiet_stmt(&mut self, s: &hir::Stmt, level: Quiet) -> bool {
        match &s.kind {
            S::Let { local: _, init } => init.as_ref().is_none_or(|e| self.quiet_value(e, level)),
            S::Expr(e) => self.quiet_expr(e, level),
            S::Return(e) => e.as_ref().is_none_or(|e| self.quiet_expr(e, level)),
            S::If { cond, then, els } => {
                self.quiet_expr(cond, level)
                    && self.quiet_block(then, level)
                    && els.as_ref().is_none_or(|b| self.quiet_block(b, level))
            }
            S::While {
                cond, body, step, ..
            } => {
                self.quiet_expr(cond, level)
                    && self.quiet_block(body, level)
                    && step.as_ref().is_none_or(|e| self.quiet_expr(e, level))
            }
            S::Break(_) | S::Continue(_) => true,
            S::Block(b) => self.quiet_block(b, level),
            S::LetPat { .. } | S::ForOf { .. } | S::Try { .. } => false,
        }
    }

    /// A quiet expression whose value needs no drop (stored in a local or a place).
    fn quiet_value(&mut self, e: &hir::Expr, level: Quiet) -> bool {
        !self.needs_drop(e.ty) && self.quiet_expr(e, level)
    }

    fn quiet_expr(&mut self, e: &hir::Expr, level: Quiet) -> bool {
        match &e.kind {
            H::Lit(_) | H::Local(..) => true,
            // A named literal is evaluated at each use, as the literal is.
            H::Global(d) => match self.hir.def(*d) {
                hir::Def::Global(g) => {
                    !g.is_slot
                        && g.c_const.is_none()
                        && g.c_global.is_none()
                        && matches!(g.init.kind, H::Lit(_))
                }
                _ => false,
            },
            H::Unary { expr: x, .. } | H::Cast(x) => self.quiet_expr(x, level),
            H::Binary { op, lhs, rhs } if level == Quiet::Callback && equality(*op) => {
                self.quiet_compared(lhs) && self.quiet_compared(rhs)
            }
            H::Binary { lhs, rhs, .. } | H::Logical { lhs, rhs, .. } => {
                self.quiet_expr(lhs, level) && self.quiet_expr(rhs, level)
            }
            H::Assign { place, value } | H::CompoundAssign { place, value, .. } => {
                // The old value is dropped too: neither may need a drop.
                !self.needs_drop(place.ty)
                    && self.quiet_place(place, level)
                    && self.quiet_value(value, level)
            }
            H::If { cond, then, els } => {
                self.quiet_expr(cond, level)
                    && self.quiet_expr(then, level)
                    && self.quiet_expr(els, level)
            }
            H::Block(b) => self.quiet_block(b, level),
            H::Field { base, mode, .. } => {
                *mode != hir::UseMode::Move
                    && !self.needs_drop(e.ty)
                    && !self.proxiable(base.ty)
                    && !self.traps_at(base, level)
                    && self.quiet_expr(base, level)
            }
            H::Index { base, index, mode } => {
                *mode != hir::UseMode::Move
                    && !self.needs_drop(e.ty)
                    && !self.traps_at(base, level)
                    && self.quiet_expr(base, level)
                    && self.quiet_expr(index, level)
            }
            // A struct of plain values (`Varint { value, len }`): it lives in the function's
            // own memory.
            H::AdtLit {
                fields, converted, ..
            } => {
                *converted == hir::Conversion::No
                    && !self.needs_drop(e.ty)
                    && fields.iter().all(|f| self.quiet_value(f, level))
            }
            // `a === b` of functions, objects and others that are no number: whether they are the same.
            H::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Same),
                args,
            } if level == Quiet::Callback => args.iter().all(|a| self.quiet_compared(a)),
            H::Call { callee, args } => {
                let callee_quiet = match callee {
                    hir::Callee::Def(def, targs) => match self.hir.def(*def) {
                        // Whatever a call that never returns runs, runs after the borrows'
                        // last use (module docs), if it is lent none of them.
                        hir::Def::Fn(f) if level.lends() && self.is_never(f.ret) => {
                            return args.iter().all(|a| {
                                matches!(a.kind, H::Lit(_)) || self.quiet_value(a, level)
                            });
                        }
                        hir::Def::Fn(_) => {
                            targs.is_empty() && self.quiet_as(*def, level.of_called())
                        }
                        hir::Def::ExternFn(x) => !x.is_async && x.symbol.starts_with("velt_simd_"),
                        _ => false,
                    },
                    // Onto an array the function reaches itself, a value that needs no drop.
                    hir::Callee::Intrinsic(hir::Intrinsic::ArrayPush) if level.lends() => {
                        return match args.as_slice() {
                            [array, value] => {
                                self.quiet_place(array, level) && self.quiet_value(value, level)
                            }
                            _ => false,
                        };
                    }
                    // `panic("…")`, as a call that never returns above.
                    hir::Callee::Intrinsic(_)
                        if level == Quiet::PlainArrays && self.is_never(e.ty) =>
                    {
                        return args
                            .iter()
                            .all(|a| matches!(a.kind, H::Lit(_)) || self.quiet_value(a, level));
                    }
                    hir::Callee::Intrinsic(i) => {
                        pure_intrinsic(*i)
                            && !args.iter().any(|a| {
                                self.traps_at(a, level) || velt_sema::effects::writes_place(a)
                            })
                    }
                    _ => false,
                };
                callee_quiet && args.iter().all(|a| self.quiet_expr(a, level))
            }
            _ => false,
        }
    }

    /// An operand a callback compares by `===` or `!==`: a string in a field is read where it is.
    fn quiet_compared(&mut self, e: &hir::Expr) -> bool {
        match &e.kind {
            H::Field { base, mode, .. }
                if *mode != hir::UseMode::Move
                    && matches!(self.raw_kind(e.ty), hir::TyKind::Str)
                    && !self.proxiable(base.ty)
                    && !self.traps_at(base, Quiet::Callback) =>
            {
                self.quiet_expr(base, Quiet::Callback)
            }
            _ => self.quiet_expr(e, Quiet::Callback),
        }
    }

    /// The target of an assignment: a local, or an element or field reached from one.
    fn quiet_place(&mut self, p: &hir::Expr, level: Quiet) -> bool {
        match &p.kind {
            H::Local(..) => true,
            H::Field { base, .. } => {
                !self.proxiable(base.ty)
                    && !self.traps_at(base, level)
                    && self.quiet_place(base, level)
            }
            H::Index { base, index, .. } => {
                !self.traps_at(base, level)
                    && self.quiet_place(base, level)
                    && self.quiet_expr(index, level)
            }
            _ => false,
        }
    }
}

fn equality(op: hir::BinOp) -> bool {
    matches!(op, hir::BinOp::Eq | hir::BinOp::NotEq)
}

/// Intrinsics that only read their arguments and compute: no user code (unlike `MutexWith`,
/// `Print` or `ToString`, which call methods), no allocation, nothing dropped.
pub(super) fn pure_intrinsic(i: hir::Intrinsic) -> bool {
    use hir::Intrinsic as I;
    matches!(
        i,
        I::ArrayLen
            | I::SpreadLen
            | I::MayBeUndefined
            | I::StrLen
            | I::StrByteLen
            | I::StrWord0
            | I::StrWord1
            | I::StrWord2
            | I::StrDataAddress
            | I::StrCharCodeAt
            | I::StrByteAt
            | I::AddressLoad
            | I::SymbolAddress
            | I::SymbolAt
            | I::ExportedAddress
            | I::CFunctionOf
            | I::NativeCallbackTrampoline
            | I::NativeCallbackDrain
            | I::StrAsciiWords
            | I::StrBorrowedWords
            | I::StrFromWords
            | I::StrLoadU8x16
            | I::StrLoadPartialU8x16
            | I::Sqrt
            | I::Floor
            | I::Ceil
            | I::Round
            | I::Trunc
            | I::FAbs
            | I::SimdShuffle(..)
    )
}
