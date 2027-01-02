//! `for…of` over arrays. Elements are visited in order with a counter `k` that is advanced
//! before the body runs, so `continue` jumps straight back to the condition.
//!
//! - Borrowing loop: the binding borrows (or copies) element `k` of the iterated place. When
//!   the body may replace or remove that element (`ForOf { share_elems: true }`, `xs[i] = …`),
//!   each borrowing binding takes a share of what it binds instead, owned by the iteration
//!   (`RefBinds::Share`), so the old element lives as long as the binding, as in JS.
//! - Consuming loop (`ForOf { consume: true }`, an owned temporary array): element `k` is
//!   moved into the (owned) binding. The array is owned by a scope entry
//!   ([`DropEntry::ConsumedArray`]) that drops the elements `k..len` not reached yet — none after
//!   a normal exit, the rest after `break` / `return` / `throw` — and frees the buffer.

use std::rc::Rc;

use velt_sema::hir::{self, Pat, TyId};

use super::for_of_shared::ArrayHeld;
use super::operand::proj;
use super::pattern::RefBinds;
use super::stabilize::shared_place;
use super::{cint, ice, DropEntry, FnLower, ScopeKind};
use crate::vir::{BinOp, Local, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// `for (const <binding> of iter) body`.
    pub(super) fn for_of(
        &mut self,
        label: &Option<String>,
        binding: &Pat,
        iter: &hir::Expr,
        body: &hir::Block,
        consume: bool,
        (share_elems, elems_stay): (bool, bool),
    ) {
        // `for (const x of boom())`: the loop is never reached (never_operand.rs). Nor has a value of
        // type `never` elements where its code goes on (`await Promise.reject(e)`, which may throw).
        let never = self.sub(iter.ty);
        if self.diverges(iter) || self.cx.is_never(never) {
            self.expr_stmt(iter);
            return;
        }
        self.note_unset_use(iter, super::unset_reads::UnsetUse::Iterate);
        // In user code; std's own loops take the box as empty, as Node's `new Set(undefined)`.
        if self.user_body {
            self.check_undefined_path(iter, |name| format!("TypeError: {name} is not iterable"));
        }
        // A table is iterated where it is stored, whatever arrays of its type are in this
        // program: its header is the inline value.
        let table = match consume {
            true => None,
            false => self.table_read(iter),
        };
        // A frozen array changes for nobody, and is not counted: iterated in place, its
        // elements bound by reference are frozen too (frozen.rs).
        let frozen = !consume && self.frozen_root(iter);
        if frozen {
            self.freeze_bindings(binding);
        }
        // Handed to a function value (sema `exclusive`), but on fields written nowhere: the array
        // stays, however its contents change, so the loop needs no reference of its own, which
        // would count every array of the type.
        if let Some(place) = shared_place(iter).filter(|_| table.is_none() && !frozen && !consume) {
            let aty = self.sub(iter.ty);
            if !self.cx.boxed(aty) && self.stays_put(place) {
                return self.for_of_shared(
                    label,
                    binding,
                    place,
                    body,
                    ArrayHeld::Frame,
                    (share_elems, elems_stay),
                );
            }
        }
        if table.is_none() && !frozen && self.iterates_shared(iter) {
            let held = match consume {
                true => ArrayHeld::Consumed,
                false => ArrayHeld::Shared,
            };
            return self.for_of_shared(label, binding, iter, body, held, (share_elems, elems_stay));
        }
        self.push_scope(ScopeKind::Temps);
        let aty = self.sub(iter.ty);
        if !matches!(self.cx.kind(aty), hir::TyKind::Array(_)) {
            ice("for…of over a non-array value");
        }
        let elem = self.elem_ty(aty);
        let arr = if consume {
            let v = self.consume(iter);
            let avt = self.cx.ty(aty);
            Place::local(self.copy_to_temp(v, avt))
        } else {
            match table {
                Some(table) => table,
                None => {
                    let v = self.expr(iter);
                    let p = self.place_of(v, aty);
                    // A frozen array may be a counted box (the other loop's case otherwise).
                    match frozen {
                        true => self.content(&p, aty),
                        false => p,
                    }
                }
            }
        };
        let len = self.rvalue_temp(
            Ty::U64,
            Rvalue::Use(Operand::Copy(proj(&arr, Proj::Field(1)))),
        );
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        let owner = consume && !self.dead();
        if owner {
            self.push_scope(ScopeKind::Block);
            let owner = DropEntry::ConsumedArray {
                arr: arr.clone(),
                next: k,
                elem,
            };
            self.scopes
                .last_mut()
                .unwrap_or_else(|| ice("no scope"))
                .drops
                .push(owner);
        }
        let first = self.loop_start();
        let (cond_bb, body_bb, exit) = (self.new_block(), self.new_block(), self.new_block());
        self.goto(cond_bb);
        self.switch_to(cond_bb);
        let kv = Operand::Copy(Place::local(k));
        let more = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, kv.clone(), len));
        self.branch(more, body_bb, exit);
        self.switch_to(body_bb);
        self.push_scope(ScopeKind::Loop {
            label: label.clone(),
            brk: exit,
            cont: cond_bb,
        });
        self.push_scope(ScopeKind::Block);
        let ep = self.elem_place(&arr, kv.clone(), elem);
        let next = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, kv, cint(1, Ty::U64)));
        self.assign(Place::local(k), Rvalue::Use(next));
        if consume {
            // Element `k - 1` now belongs to the binding (what it does not move is dropped
            // with the iteration's scope).
            let how = (binding, RefBinds::Proven, false);
            let stores = self.stores_while_bound(binding, Some(body));
            self.bind_declared(how, stores, &ep, elem, true);
            self.own_rest(ep, elem, Rc::new(binding.clone()));
        } else if frozen {
            // Bindings into a counted element would take shares (pattern.rs): not here.
            let outer = std::mem::replace(&mut self.frozen_binds, true);
            self.bind_pat(binding, &ep, elem, false);
            self.frozen_binds = outer;
        } else {
            if !share_elems {
                self.lend_element(binding);
            }
            // The parts of an element may be written through another reference to it.
            let how = match share_elems {
                true => RefBinds::Share,
                false => RefBinds::Proven,
            };
            let stores = self.stores_while_bound(binding, Some(body));
            self.refers_to_element(binding, Some(iter));
            self.bind_declared((binding, how, share_elems), stores, &ep, elem, false);
        }
        self.block(body);
        self.pop_scope();
        self.goto(cond_bb);
        self.pop_scope();
        self.note_loop(cond_bb, first);
        self.switch_to(exit);
        if owner {
            self.pop_scope();
        }
        self.pop_scope();
    }

    /// Cleanup of a consumed array: drop elements `next..len`, then free the buffer.
    pub(super) fn drop_consumed(&mut self, arr: &Place, next: Local, elem: TyId) {
        if self.cx.needs_drop(elem) {
            let j = self.temp(Ty::U64);
            self.assign(
                Place::local(j),
                Rvalue::Use(Operand::Copy(Place::local(next))),
            );
            let len = Operand::Copy(proj(arr, Proj::Field(1)));
            self.count_loop(j, len, |lw, j| {
                let p = lw.elem_place(arr, j, elem);
                lw.drop_glue(p, elem);
            });
        }
        self.free_buffer(arr, elem);
    }
}
