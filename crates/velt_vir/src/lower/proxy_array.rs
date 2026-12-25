//! An `any` that holds an array for a conversion to an array type (array_view.rs): an array, or a
//! `Proxy` whose target, through proxies of proxies, is one, as `Array.isArray` says in JavaScript
//! (#5833). The conversion makes a view of either. A view reads and writes its original through
//! `any`, so a proxy's traps run for the `T[]` as they do for the proxy, and the view given back as an
//! `any` is the proxy itself. A program without proxies asks only for an array.

use super::any_set_site::ARRAY_ID;
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Does the `any` at `p`, whose table is `desc`, hold an array or a proxy of one?
    pub(super) fn holds_array(&mut self, p: &Place, desc: Operand) -> Operand {
        let array = cint(ARRAY_ID as i128, Ty::U64);
        let id = self.vtable_class_id(desc.clone());
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, array.clone()));
        let boxing = &self.cx.boxing;
        if !boxing.proxies_anywhere.get() || boxing.proxy_class.get().is_none() {
            return is;
        }
        // The target of each proxy on the way, read directly: `Array.isArray` runs no trap.
        let found = Place::local(self.temp(Ty::Bool));
        self.assign(found.clone(), Rvalue::Use(is.clone()));
        let (data, table) = (
            Place::local(self.temp(Ty::Ptr)),
            Place::local(self.temp(Ty::Ptr)),
        );
        self.assign(
            data.clone(),
            Rvalue::Use(Operand::Copy(proj(p, Proj::Field(0)))),
        );
        self.assign(table.clone(), Rvalue::Use(desc));
        let (test, step, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is, done, test);
        self.switch_to(test);
        let pt = self.proxy_table();
        let proxy = Rvalue::Binary(BinOp::Eq, Operand::Copy(table.clone()), pt);
        let proxy = self.rvalue_temp(Ty::Bool, proxy);
        self.branch(proxy, step, done);
        self.switch_to(step);
        let pty = self.cx.proxy_class_ty();
        let target = self.proxy_hot_place(&Operand::Copy(data.clone()), pty, 0);
        let (d, t) = (
            self.rvalue_temp(
                Ty::Ptr,
                Rvalue::Use(Operand::Copy(proj(&target, Proj::Field(0)))),
            ),
            self.rvalue_temp(
                Ty::Ptr,
                Rvalue::Use(Operand::Copy(proj(&target, Proj::Field(1)))),
            ),
        );
        self.assign(data, Rvalue::Use(d));
        self.assign(table, Rvalue::Use(t.clone()));
        let id = self.vtable_class_id(t);
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, array));
        self.assign(found.clone(), Rvalue::Use(is.clone()));
        self.branch(is, done, test);
        self.switch_to(done);
        Operand::Copy(found)
    }
}
