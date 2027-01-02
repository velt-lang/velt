//! The caller's own objects a `read` callback stores into the caller's containers (#3126):
//! objects of the code outside every read, counted by that code's counts, with their parts
//! counted by them. A keep transfer (caller_stores.rs `keep_for_caller`) would take one outside
//! the lock set for an object the reader made, whose parts the reader held uncounted, and count
//! those parts once more. So the store of such an object as a whole takes only its reference,
//! and one inside a value the reader makes (`{ o: out }`) is recorded as kept as itself first
//! (`lkKeptAgain`), which keeps the transfer out of its parts.

use velt_sema::hir::{self, ExprKind as K, Intrinsic, LocalId, StmtKind as S, TyId, TyKind};

use super::cint;
use super::class_test::ClassWord;
use super::operand::proj;
use super::rw_calls::LockCall;
use super::FnLower;
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

/// How deep `callers_object` follows conditions and a callback's variables.
const DEPTH: u32 = 8;

impl FnLower<'_, '_> {
    /// Is `ty` a function value's type, or an option of one (`(() => T) | null`)?
    pub(super) fn fn_value_type(&mut self, ty: TyId) -> bool {
        let t = match self.cx.kind(ty) {
            TyKind::Option(e, _) => e,
            _ => ty,
        };
        matches!(self.cx.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_))
    }

    /// Does the caller count a value of type `ty` as any object, its parts counted by it: a
    /// counted object outside the lock set, or a function value, that reaches the lock set? (A
    /// lock-set object of the caller's the reader holds uncounted: its store counts it.)
    pub(super) fn callers_own_type(&mut self, ty: TyId) -> bool {
        if !self.cx.reaches_lock_set(ty) {
            return false;
        }
        if self.fn_value_type(ty) {
            return true;
        }
        // A record or a tuple held inline (`{ g: Gen<number> }`, `[Arr, number]`): when each
        // part that reaches the lock set is such a value, as each is on its own.
        if self.inline_parts(ty) {
            let tys = self.cx.part_types(ty);
            return (tys.into_iter())
                .all(|t| !self.cx.reaches_lock_set(t) || self.callers_own_type(t));
        }
        let t = match self.cx.kind(ty) {
            TyKind::Option(e, _) => e,
            _ => ty,
        };
        self.cx.ty(ty) == Ty::Ptr && self.cx.counted(t) && !self.cx.lock_counted(t)
    }

    /// Is `ty` an object of a counted class outside the lock set (or an option of one), which
    /// every holder counts as any object?
    pub(super) fn outside_object(&mut self, ty: TyId) -> bool {
        let t = match self.cx.kind(ty) {
            TyKind::Option(e, _) => e,
            _ => ty,
        };
        self.cx.is_class(t) && self.cx.ty(ty) == Ty::Ptr && self.callers_own_type(ty)
    }

    /// Is `e`, in a `read` callback that code outside read mode calls, one of that code's own
    /// objects as a whole: a variable the callback captured from it (`caller_capture`) that
    /// nothing can assign during the reads, since it lives in no cell (`LocalDef::boxed`: any
    /// closure assigning a captured variable shares a cell with it); also chosen by a condition
    /// or a `match`, or through a variable of the callback's own bound to such a value by its
    /// `let` and never assigned after. Its object stays alive until the reads end: the code
    /// holding it waits for them.
    pub(super) fn callers_object(&mut self, e: &hir::Expr) -> bool {
        self.own_captures && self.callers_object_at(e, 0)
    }

    fn callers_object_at(&mut self, e: &hir::Expr, depth: u32) -> bool {
        if depth > DEPTH {
            return false;
        }
        match &e.kind {
            K::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => self.callers_object_at(&args[0], depth + 1),
            K::WrapSome(b) | K::Upcast(b) => self.callers_object_at(b, depth + 1),
            K::If { then, els, .. } => {
                self.callers_object_at(then, depth + 1) && self.callers_object_at(els, depth + 1)
            }
            K::Match { arms, .. } => {
                !arms.is_empty()
                    && arms.iter().all(|a| {
                        let t = self.sub(a.body.ty);
                        self.cx.is_never(t) || self.callers_object_at(&a.body, depth + 1)
                    })
            }
            K::Local(l, _) => {
                let l = *l;
                let Some(hir::Def::Fn(f)) = self.cx.cur_def.map(|d| self.cx.hir.def(d)) else {
                    return false;
                };
                if f.body.locals[l.0 as usize].boxed {
                    return false;
                }
                if f.captures.iter().any(|c| c.inner == l) {
                    return self.caller_capture(l);
                }
                // A variable of the callback's own, never assigned after its `let`.
                if f.body.locals[l.0 as usize].mutable {
                    return false;
                }
                match let_init(&f.body.block, l) {
                    Some(init) => self.callers_object_at(&init, depth + 1),
                    None => false,
                }
            }
            _ => false,
        }
    }

    /// Before the store of `e` (`held_by_caller`), a value the reader makes holding the caller's
    /// own objects (`callers_object`) outside the lock set (`{ o: out }`, `[[7]], out`): each is
    /// recorded as kept as itself in these reads (`lkKeptAgain`), so the
    /// transfer leaves its parts alone. Each branch of a condition is recorded, the one not
    /// taken too: the record only keeps its parts from being counted again, which the caller
    /// holds counted, and it stays alive until the reads end (`callers_object`), as the record
    /// requires (read_mode.velt `M_KEPT`).
    pub(super) fn note_callers_own(&mut self, e: &hir::Expr) {
        if self.dead() {
            return;
        }
        match &e.kind {
            K::ArrayLit(xs) | K::Tuple(xs) => xs.iter().for_each(|x| self.note_callers_own(x)),
            K::AdtLit { fields: xs, .. }
            | K::New { args: xs, .. }
            | K::Variant { args: xs, .. } => xs.iter().for_each(|x| self.note_callers_own(x)),
            K::WrapSome(b) | K::Upcast(b) => self.note_callers_own(b),
            K::If { then, els, .. } => {
                self.note_callers_own(then);
                self.note_callers_own(els);
            }
            K::Match { arms, .. } => arms.iter().for_each(|a| self.note_callers_own(&a.body)),
            K::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => self.note_callers_own(&args[0]),
            K::Local(l, _) => {
                let ty = self.sub(e.ty);
                let object = self.cx.ty(ty) == Ty::Ptr && self.callers_own_type(ty);
                if !object || !self.callers_object(e) {
                    return;
                }
                let Some(p) = self.local_target(*l) else {
                    return;
                };
                let o = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(p)));
                let seen = self.temp(Ty::U8);
                self.rw_call(LockCall::LkKeptAgain, vec![o], Some(Place::local(seen)));
            }
            _ => {}
        }
    }
}

/// The value `l` is bound to by its `let` in `b`, if it has one.
pub(super) fn let_init(b: &hir::Block, l: LocalId) -> Option<hir::Expr> {
    b.stmts.iter().find_map(|s| match &s.kind {
        S::Let {
            local,
            init: Some(init),
        } if *local == l => Some(init.clone()),
        S::If { then, els, .. } => {
            let_init(then, l).or_else(|| els.as_deref().and_then(|e| let_init(e, l)))
        }
        S::While { body, .. } | S::ForOf { body, .. } => let_init(body, l),
        S::Block(body) => let_init(body, l),
        S::Try {
            body,
            catch,
            finally,
        } => let_init(body, l)
            .or_else(|| catch.as_ref().and_then(|(_, c)| let_init(c, l)))
            .or_else(|| finally.as_ref().and_then(|f| let_init(f, l))),
        _ => None,
    })
}

impl FnLower<'_, '_> {
    /// In a keep (glue/transfer_env.rs), the caller's capture at `slot` of type `ty`, which
    /// read mode may hold uncounted: transferred as any value, except what a test of the value
    /// at run time positively finds to be the caller's own (anything it cannot decide is
    /// transferred, which is safe): an interface value, looked through its adapters, whose
    /// object is of a counted class outside the lock set (any instance of a generic one; the
    /// transfer would keep its parts once more, the caller's own, counted already); a null
    /// one; and such values in a record's or a tuple's fields, each decided the same way.
    pub(super) fn keep_callers_capture(&mut self, slot: Place, ty: TyId) {
        match self.cx.kind(ty) {
            TyKind::Dyn(..) => {
                let (done, other) = (self.new_block(), self.new_block());
                self.adapter_is_own(&slot, ty, None, done);
                let roots = self.own_class_roots();
                if roots.is_empty() {
                    self.transfer_in_place(slot, ty);
                    self.goto(done);
                    return self.switch_to(done);
                }
                let inner = self.through_adapters(&slot, ty);
                let proxies = self.cx.has_proxies();
                let display = self.dyn_class_word(&inner, proxies, ClassWord::Display);
                for root in roots {
                    let both = self.display_test(display.clone(), root);
                    let next = self.new_block();
                    self.branch(both, done, next);
                    self.switch_to(next);
                }
                self.goto(other);
                self.switch_to(other);
                self.transfer_in_place(slot, ty);
                self.goto(done);
                self.switch_to(done);
            }
            TyKind::Option(e, _) if self.decided_inside(e) => {
                let some = self.option_is_some(&slot, ty);
                let (yes, done) = (self.new_block(), self.new_block());
                self.branch(some, yes, done);
                self.switch_to(yes);
                let payload = self.some_payload(&slot, ty);
                self.keep_callers_capture(payload, e);
                self.goto(done);
                self.switch_to(done);
            }
            TyKind::Adt(..) | TyKind::Tuple(_)
                if !self.cx.is_class(ty) && !self.cx.boxed(ty) && !self.is_enum(ty) =>
            {
                let tys = self.cx.part_types(ty);
                for (i, t) in tys.into_iter().enumerate() {
                    // A part that is the caller's own as a whole (`{ g: Gen<number>, s: Src }`).
                    if !self.cx.is_unit(t)
                        && self.cx.reaches_lock_set(t)
                        && !self.callers_own_type(t)
                    {
                        let fp = self.field_place(&slot, ty, i as u32);
                        self.keep_callers_capture(fp, t);
                    }
                }
            }
            _ => self.transfer_in_place(slot, ty),
        }
    }

    /// Goes to `own` (setting `out`) when the caller's interface value at `slot` (of type `ty`)
    /// is an adapter (`G<number[]>` held as `G<unknown>`): the caller made it outside the
    /// reads, and it counts what it wraps as any object, a lock-set one too (adapters.rs).
    fn adapter_is_own(&mut self, slot: &Place, ty: TyId, out: Option<&Place>, own: vir::BlockId) {
        if !self.cx.has_adapters() || self.cx.is_dynamic(ty) || self.cx.is_narrow_dynamic(ty) {
            return;
        }
        let id = self.vtable_class_id(Operand::Copy(proj(slot, Proj::Field(1))));
        let ask = cint(super::adapters::ASK_INNER as i128, Ty::U64);
        let wraps = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, ask));
        let (yes, next) = (self.new_block(), self.new_block());
        self.branch(wraps, yes, next);
        self.switch_to(yes);
        if let Some(out) = out {
            let t = Operand::Const(crate::vir::Const::Bool(true), Ty::Bool);
            self.assign(out.clone(), Rvalue::Use(t));
        }
        self.goto(own);
        self.switch_to(next);
    }

    /// Does `keep_callers_capture` decide a value of `ty` by more than its transfer: an
    /// interface value, or a record or a tuple holding one?
    pub(super) fn decided_inside(&mut self, ty: TyId) -> bool {
        match self.cx.kind(ty) {
            TyKind::Dyn(..) => true,
            TyKind::Adt(..) | TyKind::Tuple(_)
                if !self.cx.is_class(ty) && !self.cx.boxed(ty) && !self.is_enum(ty) =>
            {
                let tys = self.cx.part_types(ty);
                tys.into_iter().any(|t| self.decided_inside(t))
            }
            _ => false,
        }
    }

    /// Is the caller's value at `slot` of type `ty` positively its own at run time
    /// (`keep_callers_capture`), as a `bool` operand: an interface value whose object is of a
    /// counted class outside the lock set, null, or a record or a tuple of such values. A type
    /// the test does not decide is `false`.
    pub(super) fn callers_value_own(&mut self, slot: &Place, ty: TyId) -> Operand {
        let out = Place::local(self.temp(Ty::Bool));
        self.assign(
            out.clone(),
            Rvalue::Use(Operand::Const(crate::vir::Const::Bool(false), Ty::Bool)),
        );
        match self.cx.kind(ty) {
            TyKind::Dyn(..) => {
                let done = self.new_block();
                self.adapter_is_own(slot, ty, Some(&out), done);
                let roots = self.own_class_roots();
                if roots.is_empty() {
                    self.goto(done);
                    self.switch_to(done);
                    return Operand::Copy(out);
                }
                let inner = self.through_adapters(slot, ty);
                let proxies = self.cx.has_proxies();
                let display = self.dyn_class_word(&inner, proxies, ClassWord::Display);
                for root in roots {
                    let both = self.display_test(display.clone(), root);
                    let (yes, next) = (self.new_block(), self.new_block());
                    self.branch(both, yes, next);
                    self.switch_to(yes);
                    self.assign(
                        out.clone(),
                        Rvalue::Use(Operand::Const(crate::vir::Const::Bool(true), Ty::Bool)),
                    );
                    self.goto(done);
                    self.switch_to(next);
                }
                self.goto(done);
                self.switch_to(done);
            }
            TyKind::Option(e, _) if self.decided_inside(e) => {
                let some = self.option_is_some(slot, ty);
                let (yes, none, done) = (self.new_block(), self.new_block(), self.new_block());
                self.branch(some, yes, none);
                self.switch_to(none);
                self.assign(
                    out.clone(),
                    Rvalue::Use(Operand::Const(crate::vir::Const::Bool(true), Ty::Bool)),
                );
                self.goto(done);
                self.switch_to(yes);
                let payload = self.some_payload(slot, ty);
                let own = self.callers_value_own(&payload, e);
                self.assign(out.clone(), Rvalue::Use(own));
                self.goto(done);
                self.switch_to(done);
            }
            TyKind::Adt(..) | TyKind::Tuple(_)
                if !self.cx.is_class(ty) && !self.cx.boxed(ty) && !self.is_enum(ty) =>
            {
                self.assign(
                    out.clone(),
                    Rvalue::Use(Operand::Const(crate::vir::Const::Bool(true), Ty::Bool)),
                );
                let tys = self.cx.part_types(ty);
                let done = self.new_block();
                for (i, t) in tys.into_iter().enumerate() {
                    if self.cx.is_unit(t) || !self.cx.reaches_lock_set(t) {
                        continue;
                    }
                    let fp = self.field_place(slot, ty, i as u32);
                    let own = self.callers_value_own(&fp, t);
                    let (go, not) = (self.new_block(), self.new_block());
                    self.branch(own, go, not);
                    self.switch_to(not);
                    self.assign(
                        out.clone(),
                        Rvalue::Use(Operand::Const(crate::vir::Const::Bool(false), Ty::Bool)),
                    );
                    self.goto(done);
                    self.switch_to(go);
                }
                self.goto(done);
                self.switch_to(done);
            }
            _ => {}
        }
        Operand::Copy(out)
    }

    /// The roots of the counted class hierarchies outside the lock set: an object of one of them
    /// (`class_test.rs` `display_test`) is the caller's own when the caller holds it. Both
    /// callers test a dynamic value, which never holds std's table of added properties
    /// (`ADDED_PROPS_ENTRY`): left out, as sema leaves it out of its dispatches over the classes
    /// a dynamic value may hold. In class id order, the order of the tests: an id comes from the
    /// class's qualified name (class_ids.rs), where a `DefId` numbers it in the order std's
    /// modules loaded, which differs between std loaded up front and on demand.
    pub(super) fn own_class_roots(&mut self) -> Vec<velt_sema::hir::DefId> {
        super::record::answer("own_class_roots", (), |o| self.find_own_class_roots(o))
    }

    fn find_own_class_roots(
        &mut self,
        o: super::record::Overview<'_>,
    ) -> Vec<velt_sema::hir::DefId> {
        let added = (self.cx).std_hook_if_loaded(velt_common::std_hooks::ADDED_PROPS_ENTRY);
        let roots: Vec<velt_sema::hir::DefId> = (self.cx.boxing.roots.all(o))
            .filter(|r| !self.cx.boxing.lock_roots.contains(*r) && Some(**r) != added)
            .copied()
            .collect();
        let mut keyed: Vec<(u64, velt_sema::hir::DefId)> = roots
            .into_iter()
            .map(|r| (self.cx.class_id(r), r))
            .collect();
        keyed.sort_unstable_by_key(|&(id, _)| id);
        keyed.into_iter().map(|(_, r)| r).collect()
    }
}
