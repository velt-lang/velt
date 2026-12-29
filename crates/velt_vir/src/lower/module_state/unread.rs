//! The module constants nothing reads (#7647): `export const Button = (p: Props) => …` of a
//! library whose index the program imports. Making such a value does nothing but make it, so where
//! no function that was lowered reads its slot, the module state's initializer leaves it out, with
//! all that only it calls. The slot stays zero: neither the drop at exit nor a worker's copy looks
//! at it.
//!
//! Which slots are read is known once the rest of the program is built. The module state's
//! functions wait until then ([`Cx::settle_slots`], from `Cx::drain`). An initializer that is
//! needed reads others: those its code names are followed here, before anything is built of it; one
//! reached some other way is found when it is lowered, and the module state's functions are built
//! again.
//!
//! Not for `velt dev`, whose reloads may read any slot of the running program, nor for std's
//! constants, which sema leaves out by module (`lazy_std`).

use rustc_hash::FxHashMap;

use velt_sema::hir::{self, Callee, DefId, ExprKind as E, Intrinsic as I, StmtKind as S, TyKind};

use super::super::frame_envs::children;
use super::super::record::{self, Say as _};
use super::super::{Cx, FuncId, Work};

/// What is known of the slots while the program is lowered.
#[derive(Default)]
pub(in crate::lower) struct Unread {
    /// Some slot may be left out: `open[i]` says which. Empty: every slot is initialized.
    open: Vec<bool>,
    /// The slots needed so far, and those whose initializers were not followed yet.
    needed: Vec<bool>,
    todo: Vec<u32>,
    /// The code followed.
    seen: rustc_hash::FxHashSet<DefId>,
    /// Module state's functions, until the slots are settled.
    held: Vec<(FuncId, Work)>,
    /// The slots left out as module state's functions were built last.
    out: Option<Vec<bool>>,
    /// `velt_main` was built as of a program without module state.
    main_without: bool,
}

/// Is `w` a function built for every slot of the module state?
fn of_all_slots(w: &Work) -> bool {
    matches!(
        w,
        Work::ModuleInit(..) | Work::ModuleDrop | Work::ModuleCopy
    )
}

impl Unread {
    fn need(&mut self, slot: u32) {
        if let Some(n) = self.needed.get_mut(slot as usize) {
            if !std::mem::replace(n, true) {
                self.todo.push(slot);
            }
        }
    }

    /// Keeps `work` for later when it is about slots not settled yet.
    pub(in crate::lower) fn holds(&mut self, f: FuncId, work: &Work) -> bool {
        let holds = !self.open.is_empty() && self.out.is_none() && of_all_slots(work);
        if holds {
            self.held.push((f, work.clone()));
        }
        holds
    }
}

impl Cx<'_> {
    /// Finds the slots that may be left out: the app's whose initializers only make a value.
    pub(in crate::lower) fn find_silent_slots(&mut self) {
        let Some(ms) = self.hir.module_state().filter(|_| !self.jit) else {
            return;
        };
        let mut silent = Silent {
            cx: self,
            memo: FxHashMap::default(),
        };
        let open: Vec<bool> = (ms.slots.iter().zip(0..))
            .map(|(&d, i)| match silent.cx.hir.def(d) {
                hir::Def::Global(g) => {
                    let below = |reads: u32| reads <= i;
                    !g.name.starts_with("std/") && silent.expr(&g.init, false).is_some_and(below)
                }
                _ => false,
            })
            .collect();
        if !open.contains(&true) {
            return;
        }
        self.unread.needed = vec![false; open.len()];
        for (i, _) in (0..).zip(&open).filter(|(_, open)| !**open) {
            self.unread.need(i);
        }
        self.unread.open = open;
    }

    /// The function being built reaches slot `slot`.
    pub(in crate::lower) fn note_slot(&mut self, slot: u32) {
        record::named("module_slot", || slot.say());
        self.unread.need(slot);
    }

    /// Was slot `slot` left out? Asked by module state's functions, which every program has of its
    /// own.
    pub(in crate::lower) fn left_out(&self, slot: u32) -> bool {
        record::own("the slots nothing reads");
        let out = self.unread.out.as_ref();
        out.is_some_and(|o| o.get(slot as usize) == Some(&true))
    }

    /// Has the program module state, as far as `velt_main` has to set it up and drop it? Not where
    /// no slot is needed.
    pub(in crate::lower) fn module_state_needed(&mut self) -> bool {
        let needed = self.unread.open.is_empty() || self.unread.needed.contains(&true);
        self.unread.main_without |= !needed;
        self.hir.module_state().is_some() && needed
    }

    /// Builds module state's functions once everything else asked for is built, for the slots
    /// needed by then; again when what was built since needs another. Whether it built any.
    pub(in crate::lower) fn settle_slots(&mut self) -> bool {
        if self.unread.open.is_empty() {
            return false;
        }
        while let Some(slot) = self.unread.todo.pop() {
            self.follow_slot(slot);
        }
        // What is built after `velt_main` needs the first one.
        if self.unread.main_without && self.unread.needed.contains(&true) {
            let main = self.work_map.get(&Work::Main).copied();
            if let Some(f) = main.filter(|f| self.funcs[f.0 as usize].is_some()) {
                self.unread.main_without = false;
                self.lower_again(f, &Work::Main);
                return true;
            }
        }
        let out: Vec<bool> = self.unread.needed.iter().map(|n| !n).collect();
        let held = std::mem::take(&mut self.unread.held);
        if self.unread.out.is_none() && held.is_empty() {
            return false;
        }
        let before = self.unread.out.replace(out);
        if before.is_none() {
            held.iter().for_each(|(f, w)| self.build_now(*f, w));
            return true;
        }
        if before == self.unread.out {
            return false;
        }
        let mut again: Vec<(FuncId, Work)> = (self.work_map.iter())
            .filter(|(w, f)| of_all_slots(w) && self.funcs[f.0 as usize].is_some())
            .map(|(w, &f)| (f, w.clone()))
            .collect();
        again.sort_by_key(|(f, _)| f.0);
        again.iter().for_each(|(f, w)| self.lower_again(*f, w));
        true
    }

    /// Needs what the initializer of `slot`, and the app's code it names, names of the module
    /// state.
    fn follow_slot(&mut self, slot: u32) {
        let hir = self.hir;
        let d = hir.module_state().map(|m| m.slots[slot as usize]);
        let mut todo: Vec<DefId> = d.into_iter().collect();
        while let Some(d) = todo.pop() {
            let mut names = |e: &hir::Expr| match &e.kind {
                E::Global(d)
                | E::Closure(d)
                | E::FnRef(d, _)
                | E::Call {
                    callee: Callee::Def(d, _),
                    ..
                } => todo.push(*d),
                E::New { def, .. } => {
                    if let hir::Def::Adt(a) = hir.def(*def) {
                        todo.extend(a.ctor);
                    }
                }
                _ => {}
            };
            match hir.def(d) {
                hir::Def::Global(g) => {
                    let of = self.slot_index.get(&d).copied();
                    if let Some(of) = of.filter(|&of| of != slot) {
                        self.unread.need(of);
                    } else if self.unread.seen.insert(d) {
                        super::walk_expr_all(&g.init, &mut names);
                    }
                }
                hir::Def::Fn(f) if !f.name.starts_with("std/") && self.unread.seen.insert(d) => {
                    super::walk_block_all(&f.body.block, &mut names);
                }
                _ => {}
            }
        }
    }
}

/// Finds initializers whose evaluation only makes a value: no output, no write anything else sees,
/// no error, no loop and no recursion (which may not end, or run out of stack), nothing that a drop
/// at exit would run. What isn't known here to be so isn't.
struct Silent<'c, 'h> {
    cx: &'c Cx<'h>,
    /// The functions looked at; one being looked at is `None`, as one that calls itself.
    memo: FxHashMap<DefId, Reads>,
}

/// `None`: it does something. Else the slots it reads are all below this one: a slot read before
/// its initializer ran is an error.
type Reads = Option<u32>;

impl Silent<'_, '_> {
    fn all<'e>(&mut self, es: impl IntoIterator<Item = &'e hir::Expr>, ctor: bool) -> Reads {
        let mut most = 0;
        for e in es {
            most = most.max(self.expr(e, ctor)?);
        }
        Some(most)
    }

    /// `ctor`: in a constructor's body, whose first local is the new object.
    fn expr(&mut self, e: &hir::Expr, ctor: bool) -> Reads {
        match &e.kind {
            E::Lit(_) | E::Local(..) | E::ConstArray(_) | E::Closure(_) | E::FnRef(..) => Some(0),
            E::Global(d) => self.global(*d),
            E::Unary { expr: x, .. } | E::Cast(x) if !self.plain(x.ty) => None,
            // Whole numbers overflow, and are divided by zero.
            E::Unary { expr: x, op }
                if *op == hir::UnOp::Neg && self.whole(x.ty) && !matches!(x.kind, E::Lit(_)) =>
            {
                None
            }
            E::Binary { op, lhs, .. } if !self.plain(lhs.ty) || self.may_trap(*op, lhs.ty) => None,
            // A field of a proxy asks its handler.
            E::Field { .. } | E::Match { .. } if self.cx.proxy_loaded => None,
            E::Match { arms, .. } if !arms.iter().all(|a| self.tells(&a.pat)) => None,
            E::AdtLit {
                converted, spread, ..
            } if *converted != hir::Conversion::No || spread.is_some() => None,
            E::AdtLit { def, .. } | E::Variant { def, .. } if self.disposes(*def) => None,
            E::Unary { .. }
            | E::Cast(_)
            | E::Binary { .. }
            | E::Logical { .. }
            | E::If { .. }
            | E::Field { .. }
            | E::Match { .. }
            | E::AdtLit { .. }
            | E::Variant { .. }
            | E::ArrayLit(_)
            | E::Tuple(_)
            | E::WrapSome(_)
            | E::UnwrapSome(..)
            | E::UnwrapVariant { .. }
            | E::Upcast(_)
            | E::ToDyn { .. } => self.parts(e, ctor),
            E::Block(b) => self.block(b, ctor),
            E::Assign { place, value } if own_place(place, ctor) => self.expr(value, ctor),
            E::New { def, args, .. } => {
                let args = self.all(args, ctor)?;
                Some(args.max(self.new_object(*def, e)?))
            }
            E::Call { callee, args } => {
                let args = self.all(args, ctor)?;
                let does = match callee {
                    Callee::Def(d, _) => self.function(*d, false)?,
                    // A reference to a value, a string made of plain ones, and a field that an object
                    // literal leaves out.
                    Callee::Intrinsic(I::Share | I::NullAs | I::StrConcat | I::FieldAbsent) => 0,
                    _ => return None,
                };
                Some(args.max(does))
            }
            _ => None,
        }
    }

    fn parts(&mut self, e: &hir::Expr, ctor: bool) -> Reads {
        let mut most = Some(0);
        children(e, &mut |x| {
            most = most.and_then(|m: u32| Some(m.max(self.expr(x, ctor)?)));
        });
        most
    }

    fn block(&mut self, b: &hir::Block, ctor: bool) -> Reads {
        let mut most = 0;
        for s in &b.stmts {
            most = most.max(match &s.kind {
                S::Let { init, .. } => self.all(init, ctor)?,
                S::Expr(e) | S::Return(Some(e)) => self.expr(e, ctor)?,
                S::Return(None) => 0,
                S::If { cond, then, els } => {
                    let cond = self.expr(cond, ctor)?;
                    let then = self.block(then, ctor)?;
                    let els = els.as_ref().map_or(Some(0), |b| self.block(b, ctor))?;
                    cond.max(then).max(els)
                }
                S::Block(b) => self.block(b, ctor)?,
                _ => return None,
            });
        }
        Some(most.max(self.all(b.value.as_deref(), ctor)?))
    }

    fn global(&mut self, d: DefId) -> Reads {
        if let Some(slot) = self.cx.slot_index.get(&d) {
            return Some(slot + 1);
        }
        let hir::Def::Global(g) = self.cx.hir.def(d) else {
            return None;
        };
        if g.c_const.is_some() || g.c_global.is_some() {
            return None;
        }
        self.once(d, |s| s.expr(&g.init, false))
    }

    /// The call of `d`, with its arguments' values at hand.
    fn function(&mut self, d: DefId, ctor: bool) -> Reads {
        let hir::Def::Fn(f) = self.cx.hir.def(d) else {
            return None;
        };
        if f.is_async || f.is_generator {
            return None;
        }
        self.once(d, |s| s.block(&f.body.block, ctor))
    }

    fn once(&mut self, d: DefId, of: impl FnOnce(&mut Self) -> Reads) -> Reads {
        if let Some(&known) = self.memo.get(&d) {
            return known;
        }
        self.memo.insert(d, None);
        let r = of(self);
        self.memo.insert(d, r);
        r
    }

    /// `new C(…)`: its fields' initializers and its constructor. A `Map` or `Set` is made empty or
    /// of an array.
    fn new_object(&mut self, d: DefId, e: &hir::Expr) -> Reads {
        let hir::Def::Adt(a) = self.cx.hir.def(d) else {
            return None;
        };
        if self.disposes(d) {
            return None;
        }
        if matches!(
            a.name.as_str(),
            "std/prelude/map::Map" | "std/collections/set::Set"
        ) {
            let E::New { args, .. } = &e.kind else {
                return None;
            };
            return args.iter().all(|x| self.array(x)).then_some(0);
        }
        let own = (a.fields.iter()).filter_map(|f| f.default.as_ref());
        let given = a.inherited_inits.iter().map(|i| &i.init);
        let fields = self.all(own.chain(given), true)?;
        let ctor = a.ctor.map_or(Some(0), |c| self.function(c, true))?;
        Some(fields.max(ctor))
    }

    fn array(&self, e: &hir::Expr) -> bool {
        match &e.kind {
            E::WrapSome(x) | E::Upcast(x) => self.array(x),
            E::Lit(hir::Lit::Null) => true,
            _ => matches!(self.cx.raw_kind(e.ty), TyKind::Array(_)),
        }
    }

    /// Does an object of `d` run code when it is dropped?
    fn disposes(&self, d: DefId) -> bool {
        matches!(self.cx.hir.def(d), hir::Def::Adt(a) if a.dispose.is_some())
    }

    /// A number, a boolean or a string: comparing and converting one runs no code.
    fn plain(&self, t: hir::TyId) -> bool {
        let k = self.cx.raw_kind(t);
        matches!(k, TyKind::Float(_) | TyKind::Bool | TyKind::Str) || self.whole(t)
    }

    fn whole(&self, t: hir::TyId) -> bool {
        matches!(self.cx.raw_kind(t), TyKind::Int(_))
    }

    fn may_trap(&self, op: hir::BinOp, t: hir::TyId) -> bool {
        use hir::BinOp as B;
        let compares = matches!(
            op,
            B::Eq | B::NotEq | B::Lt | B::LtEq | B::Gt | B::GtEq | B::BitAnd | B::BitOr | B::BitXor
        );
        self.whole(t) && !compares
    }

    /// Does matching pattern `p` look at nothing but the value's own parts?
    fn tells(&self, p: &hir::Pat) -> bool {
        use hir::PatKind as P;
        match &p.kind {
            P::Wildcard | P::Binding(..) | P::None => true,
            P::Lit(_) => self.plain(p.ty),
            P::Some(p) => self.tells(p),
            P::Variant { args, .. } => args.iter().all(|p| self.tells(p)),
            _ => false,
        }
    }
}

/// Is `p` a variable of the function that runs, or (`ctor`) a field of the object it makes?
fn own_place(p: &hir::Expr, ctor: bool) -> bool {
    match &p.kind {
        E::Local(..) => true,
        E::Field { base, .. } if ctor => matches!(base.kind, E::Local(hir::LocalId(0), _)),
        _ => false,
    }
}
