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
//! `velt dev`'s reloads may read any slot of the running program. There one left out has an
//! initializer all the same, and a drop, which do nothing (module_slot.rs): an edit that reads it
//! gives them their code, and the reload runs the initializer over the running block as it runs one that
//! changed (velt_codegen_cl `dev/refresh.rs`). It then runs later than in a new start, so only one
//! that reads no other slot, whose value may have changed since, is left out; and one that a version
//! had stays in the ones after it, with the value it has. A program whose workers have copies of module
//! state has every one.
//!
//! Not for std's constants, which sema leaves out by module (`lazy_std`).

use std::collections::BTreeSet;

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
pub(super) fn of_all_slots(w: &Work) -> bool {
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
        let Some(ms) = self.hir.module_state() else {
            return;
        };
        let jit = self.jit;
        // A worker's copy of module state is the block of one descriptor, which a save that makes a slot
        // would leave behind (std's sched_isolate.velt `ensure`).
        if jit && self.boxing.any_call_keys.contains("\u{1}isolates") {
            return;
        }
        let mut silent = Silent {
            cx: self,
            memo: FxHashMap::default(),
        };
        let open: Vec<bool> = (ms.slots.iter().zip(0..))
            .map(|(&d, i)| match silent.cx.hir.def(d) {
                // (A place without a slot is never filled: nothing is left out there.)
                hir::Def::Global(_) if ms.is_gone(i) => true,
                hir::Def::Global(g) => {
                    let reads = |reads: u32| may_read(jit, reads, i);
                    !g.name.starts_with("std/") && silent.expr(&g.init, false).is_some_and(reads)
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

    /// Notes which slots the pass's code reads, though it leaves none out.
    pub(in crate::lower) fn note_read_slots(&mut self) {
        let slots = self.hir.module_state().map_or(0, |ms| ms.slots.len());
        self.unread.needed = vec![false; slots];
    }

    /// After such a pass: is there a slot that one which leaves out does without?
    pub(in crate::lower) fn may_leave_out(&mut self) -> bool {
        let read = std::mem::take(&mut self.unread.needed);
        self.find_silent_slots();
        let open = std::mem::take(&mut self.unread.open);
        (open.iter().zip(&read)).any(|(open, read)| *open && !read)
    }

    /// The slots of these names are needed: the version before had them (`velt dev`).
    pub(in crate::lower) fn need_slots(&mut self, names: &BTreeSet<String>) {
        if names.is_empty() || self.unread.open.is_empty() {
            return;
        }
        let had = self.slot_names().filter(|(_, name)| names.contains(*name));
        let had: Vec<u32> = had.map(|(i, _)| i).collect();
        had.into_iter().for_each(|i| self.unread.need(i));
    }

    /// The names of the slots the program has.
    pub(in crate::lower) fn needed_slots(&self) -> BTreeSet<String> {
        let all = self.unread.open.is_empty();
        let needed = |i: u32| all || self.unread.needed.get(i as usize) == Some(&true);
        let names = self.slot_names().filter(|(i, _)| needed(*i));
        names.map(|(_, name)| name.to_string()).collect()
    }

    fn slot_names(&self) -> impl Iterator<Item = (u32, &'_ str)> {
        let hir = self.hir;
        let slots = hir.module_state().map_or(&[][..], |ms| &ms.slots);
        let gone = move |i: u32| hir.module_state().is_some_and(|ms| ms.is_gone(i));
        (0..)
            .zip(slots)
            .filter_map(move |(i, &d)| match hir.def(d) {
                hir::Def::Global(g) if !gone(i) => Some((i, g.name.as_str())),
                _ => None,
            })
    }

    /// After an edit of functions or initializers (kept.rs): a slot left out whose making does
    /// something now is needed.
    pub(in crate::lower) fn need_loud_slots(&mut self) {
        let Some((ms, out)) = self.hir.module_state().zip(self.unread.out.clone()) else {
            return;
        };
        let jit = self.jit;
        let mut silent = Silent {
            cx: self,
            memo: FxHashMap::default(),
        };
        let mut loud = vec![];
        for ((&d, i), _) in (ms.slots.iter().zip(0..).zip(&out)).filter(|(_, out)| **out) {
            if ms.is_gone(i) {
                continue;
            }
            let hir::Def::Global(g) = silent.cx.hir.def(d) else {
                continue;
            };
            let reads = |reads: u32| may_read(jit, reads, i);
            if !silent.expr(&g.init, false).is_some_and(reads) {
                loud.push(i);
            }
        }
        loud.into_iter().for_each(|i| self.unread.need(i));
    }

    /// After an edit that added the slots from place `first` on: which of them may be left out.
    pub(super) fn open_slots(&mut self, first: u32) {
        let hir = self.hir;
        if self.unread.open.is_empty() {
            return;
        }
        let Some(ms) = hir.module_state() else { return };
        let mut silent = Silent {
            cx: self,
            memo: FxHashMap::default(),
        };
        let mut open = vec![];
        for (&d, i) in ms.slots.iter().zip(0..).skip(first as usize) {
            let reads = |reads: u32| may_read(true, reads, i);
            open.push(match silent.cx.hir.def(d) {
                hir::Def::Global(g) if !g.name.starts_with("std/") => {
                    silent.expr(&g.init, false).is_some_and(reads)
                }
                _ => false,
            });
        }
        for (i, open) in (first..).zip(open) {
            self.unread.open.push(open);
            self.unread.needed.push(false);
            // (Its functions are built as of one left out, and again when it is found needed.)
            self.unread.out.iter_mut().for_each(|out| out.push(true));
            if !open {
                self.unread.need(i);
            }
        }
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
        // A version of `velt dev` after this one may need its first.
        let needed = self.jit || self.unread.open.is_empty() || self.unread.needed.contains(&true);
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
        // Of a slot with functions of its own, which did nothing.
        let (before, now) = (before.unwrap_or_default(), &self.unread.out);
        let is_out = |of: &[bool], i: u32| of.get(i as usize) == Some(&true);
        let turned = |w: &Work| match w {
            Work::ModuleSlot(i) | Work::ModuleSlotDrop(i) => {
                is_out(&before, *i) && !now.as_ref().is_some_and(|o| is_out(o, *i))
            }
            w => of_all_slots(w),
        };
        let mut again: Vec<(FuncId, Work)> = (self.work_map.iter())
            .filter(|(w, f)| turned(w) && self.funcs[f.0 as usize].is_some())
            .filter(|(w, _)| !self.initializes_gone(w))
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

/// Whether slot `slot` may be left out though its initializer reads the slots below `reads`: any before
/// it, but in `velt dev` (`jit`), where it may be made later than they are.
fn may_read(jit: bool, reads: u32, slot: u32) -> bool {
    match jit {
        true => reads == 0,
        false => reads <= slot,
    }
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
            E::Field { base: x, .. } if self.may_be_proxy(x.ty) => None,
            // (Which member of a union it is, or whether it is there, asks no proxy in it.)
            E::Match { scrutinee: x, .. } if !self.is_tagged(x.ty) && self.may_be_proxy(x.ty) => {
                None
            }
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
                    // A function called where it is written, as the one a pattern of a module becomes.
                    Callee::Indirect(f) => match &f.kind {
                        E::Closure(d) => self.function(*d, false)?,
                        _ => return None,
                    },
                    Callee::Intrinsic(
                        I::Share | I::NullAs | I::StrConcat | I::FieldAbsent | I::MayBeUndefined,
                    ) => 0,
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
                S::LetPat { pat, init } if self.takes_apart(pat, Some(init)) => {
                    self.expr(init, ctor)?
                }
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

    /// May a value of `t` be a proxy, or hold one that looking at its parts asks? Only what the
    /// passes before found tells which types may (proxy_close.rs). The first one takes it of none: where
    /// it finds some, they are counted, and a pass that knows them follows.
    fn may_be_proxy(&self, t: hir::TyId) -> bool {
        if !self.cx.proxy_loaded || self.plain(t) {
            return false;
        }
        if !self.cx.has_proxies() {
            return false;
        }
        match self.cx.raw_kind(t) {
            // Functions are looked at as they are written, whatever their type arguments are.
            TyKind::Adt(..) => self.cx.mentions_params(t) || self.cx.proxiable(t),
            _ => true,
        }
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

    /// A union or what may be null, which says itself what it holds?
    fn is_tagged(&self, t: hir::TyId) -> bool {
        match self.cx.raw_kind(t) {
            TyKind::Adt(d, _) => matches!(self.cx.hir.def(*d), hir::Def::Enum(_)),
            TyKind::Option(..) => true,
            _ => false,
        }
    }

    /// Does `p` give names to parts that the value has, which is `of` where that is written here? A list may
    /// be shorter than its pattern, which stops the program.
    fn takes_apart(&self, p: &hir::Pat, of: Option<&hir::Expr>) -> bool {
        use hir::PatKind as P;
        match &p.kind {
            P::Wildcard | P::Binding(..) => true,
            P::Tuple(ps) => ps.iter().all(|p| self.takes_apart(p, None)),
            P::Adt { fields } => {
                !self.may_be_proxy(p.ty) && fields.iter().all(|(_, p)| self.takes_apart(p, None))
            }
            P::Array { elems, rest: None } => {
                let has = match of.map(|e| &e.kind) {
                    Some(E::ArrayLit(given)) => given.len(),
                    _ => 0,
                };
                elems.len() <= has && elems.iter().all(|p| self.takes_apart(p, None))
            }
            _ => false,
        }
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
