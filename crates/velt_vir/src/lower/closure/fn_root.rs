//! The function a value stands for under its wrappers, and whether two values stand for one
//! (fn_wrappers.rs).

use super::super::operand::proj;
use super::super::{cfunc, cint, Cx, FnLower, Work};
use super::fn_wrappers::{FN_VALUE_ID, KIND, KIND_ANY, KIND_HIDDEN, KIND_HIDDEN_ANY, WRAPPED};
use crate::vir::{
    BinOp, Callee, Function, Inline, Local, Operand, Place, Proj, Rvalue, Terminator, Ty,
};

impl<'c, 'h> FnLower<'c, 'h> {
    /// The root of the function value at `place`, from the out-of-line [`Work::FnRoot`].
    pub(super) fn fn_root_call(&mut self, place: &Place) -> Place {
        let ca = self.cx.closure_agg();
        let out = Place::local(self.temp(Ty::Agg(ca)));
        let f = cfunc(self.cx.func(Work::FnRoot));
        let w = |k: u32| Operand::Copy(proj(place, Proj::Field(k)));
        let dst = self.addr(out.clone());
        let callee = Callee::ptr(f, vec![Ty::Ptr, Ty::Ptr, Ty::Ptr], Ty::Unit);
        self.call(callee, vec![w(0), w(1), dst], None, false);
        out
    }

    /// The function value at `place`, or, when it has the wrapper bit, the function it leads
    /// to (out of line): what a key's hash sees, the words of any value that is no wrapper.
    pub(in crate::lower) fn fn_root_out_of_line(&mut self, place: &Place) -> Place {
        if !self.cx.boxing.fn_wrappers.get() {
            return place.clone();
        }
        let ca = self.cx.closure_agg();
        let out = Place::local(self.temp(Ty::Agg(ca)));
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(place.clone())));
        let env = Operand::Copy(proj(place, Proj::Field(1)));
        let bit = self.env_bit(env);
        let tagged = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::I64)));
        let (slow, done) = (self.new_block(), self.new_block());
        self.branch(tagged, slow, done);
        self.switch_to(slow);
        let r = self.fn_root_call(place);
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(r)));
        self.goto(done);
        self.switch_to(done);
        out
    }

    /// `(a: ptr, b_code, b_env) -> bool`: [`Work::FnSame`], kept out of line so comparisons
    /// stay short.
    pub(in crate::lower) fn build_fn_same(cx: &'c mut Cx<'h>) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let ws: Vec<Local> = ["a", "b_code", "b_env"]
            .iter()
            .map(|n| lw.new_local(Ty::Ptr, Some((*n).into())))
            .collect();
        let ca = lw.cx.closure_agg();
        let pa = proj(&Place::local(ws[0]), Proj::Deref(Ty::Agg(ca)));
        let (c, e) = (
            Operand::Copy(Place::local(ws[1])),
            Operand::Copy(Place::local(ws[2])),
        );
        let pb = Place::local(lw.temp(Ty::Agg(ca)));
        lw.assign(pb.clone(), Rvalue::Aggregate(ca, vec![c, e]));
        let r = lw.fn_roots_same(&pa, &pb);
        lw.terminate(Terminator::Return(r));
        let mut func = lw.finish("_Gfn_same".into(), vec![Ty::Ptr; 3], Ty::Bool);
        func.inline = Inline::Never;
        func
    }

    /// `(code, env, out: ptr)`: [`Work::FnRoot`], kept out of line so hashes stay short.
    pub(in crate::lower) fn build_fn_root(cx: &'c mut Cx<'h>) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let code = lw.new_local(Ty::Ptr, Some("code".into()));
        let env = lw.new_local(Ty::Ptr, Some("env".into()));
        let out = lw.new_local(Ty::Ptr, Some("out".into()));
        let ca = lw.cx.closure_agg();
        let src = Place::local(lw.temp(Ty::Agg(ca)));
        let words = vec![
            Operand::Copy(Place::local(code)),
            Operand::Copy(Place::local(env)),
        ];
        lw.assign(src.clone(), Rvalue::Aggregate(ca, words));
        let root = lw.fn_root(&src);
        let dst = proj(&Place::local(out), Proj::Deref(Ty::Agg(ca)));
        lw.assign(dst, Rvalue::Use(Operand::Copy(root)));
        lw.terminate(Terminator::Return(super::super::unit()));
        let mut func = lw.finish("_Gfn_root".into(), vec![Ty::Ptr; 3], Ty::Unit);
        func.inline = Inline::Never;
        func
    }

    /// `===` of the functions the values at `a` and `b` lead to.
    pub(super) fn fn_roots_same(&mut self, a: &Place, b: &Place) -> Operand {
        let (ra, rb) = (self.fn_root(a), self.fn_root(b));
        self.roots_same(&ra, &rb)
    }

    /// `===` of two function values that are no wrappers (roots).
    pub(super) fn roots_same(&mut self, ra: &Place, rb: &Place) -> Operand {
        let w = |lw: &mut Self, k: u32| {
            let (x, y) = (proj(ra, Proj::Field(k)), proj(rb, Proj::Field(k)));
            let (x, y) = (Operand::Copy(x), Operand::Copy(y));
            lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x, y))
        };
        let (code, env) = (w(self, 0), w(self, 1));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, code, env))
    }

    /// The function value at `place` (a closure aggregate), or the one the wrappers around it
    /// stand for (module docs): what `===` and a key's hash see. Its environment never has the
    /// wrapper bit.
    pub(in crate::lower) fn fn_root(&mut self, place: &Place) -> Place {
        if !self.cx.boxing.fn_wrappers.get() {
            return place.clone();
        }
        let ca = self.cx.closure_agg();
        let wa = self.cx.wrapper_env_agg();
        let cur = Place::local(self.temp(Ty::Agg(ca)));
        self.assign(cur.clone(), Rvalue::Use(Operand::Copy(place.clone())));
        let (head, wraps_bb, body, done) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        let (held, body_any, strip) = (self.new_block(), self.new_block(), self.new_block());
        self.goto(head);
        self.switch_to(head);
        let env = Operand::Copy(proj(&cur, Proj::Field(1)));
        let env = self.rvalue_temp(Ty::Ptr, Rvalue::Use(env));
        let bit = self.env_bit(env.clone());
        let wraps = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, bit.clone(), cint(0, Ty::I64)),
        );
        self.branch(wraps, wraps_bb, done);
        self.switch_to(wraps_bb);
        let bare = self.env_without(env, bit);
        let ep = self.operand_place(bare.clone(), Ty::Ptr);
        let base = proj(&ep, Proj::Deref(Ty::Agg(wa)));
        let kind = Operand::Copy(proj(&base, Proj::Field(KIND)));
        let mut is_kind = |k: i128| {
            let eq = Rvalue::Binary(BinOp::Eq, kind.clone(), cint(k, Ty::Ptr));
            self.rvalue_temp(Ty::Bool, eq)
        };
        let (plain, entered) = (is_kind(KIND_ANY), is_kind(KIND_HIDDEN_ANY));
        let is_any = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, plain, entered));
        let other = self.new_block();
        self.branch(is_any, held, other);
        // A hidden arrow is no wrapper: the root, without the bit.
        self.switch_to(other);
        let hidden = cint(KIND_HIDDEN, Ty::Ptr);
        let is_hidden = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, kind, hidden));
        self.branch(is_hidden, strip, body);
        self.switch_to(body);
        let inner = Operand::Copy(proj(&base, Proj::Field(WRAPPED)));
        self.assign(cur.clone(), Rvalue::Use(inner));
        self.goto(head);
        // A wrapper of an `any`: the function value the `any` holds, if it holds one.
        self.switch_to(held);
        let any = proj(&base, Proj::Field(WRAPPED));
        let table = Operand::Copy(proj(&any, Proj::Field(1)));
        let id = self.vtable_class_id(table);
        let f = cint(FN_VALUE_ID as i128, Ty::U64);
        let is_fn = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, f));
        self.branch(is_fn, body_any, strip);
        // An `any` holding another callable: the wrapper is its own function, without the bit,
        // so nothing reads its environment through a tagged pointer.
        self.switch_to(strip);
        self.assign(proj(&cur, Proj::Field(1)), Rvalue::Use(bare));
        // The closure and its rest entry run on one environment, which tells them from any other.
        let none = Rvalue::Use(cint(0, Ty::Ptr));
        self.assign(proj(&cur, Proj::Field(0)), none);
        self.goto(done);
        self.switch_to(body_any);
        let data = Operand::Copy(proj(&any, Proj::Field(0)));
        let data = self.rvalue_temp(Ty::Ptr, Rvalue::Use(data));
        let dp = self.operand_place(data, Ty::Ptr);
        let inner = Operand::Copy(proj(&dp, Proj::Deref(Ty::Agg(ca))));
        self.assign(cur.clone(), Rvalue::Use(inner));
        self.goto(head);
        self.switch_to(done);
        cur
    }
}
