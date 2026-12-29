//! `AnyTo` a `Record<string, V>` from an `any` holding an object that is not that very record
//! (#1219): an object literal, a class instance, an array, or a record of other values
//! (`style: { color }` passed through `any` to a `Record<string, any>` parameter). Node reads any
//! object as a record. Velt's record is its own type, so the conversion builds one: std's hook
//! `anyToRecordAny(o)` (`V` is `any`) or `anyToRecord<V>(o)` (std/lang/hooks/any_record.velt,
//! loaded for a program that mentions `Record` and checked for one that may convert to it,
//! velt_sema `lazy_std::RECORD_HOOKS`; without it the conversion stays the `TypeError`) makes a
//! new record of the object's own enumerable entries, in its order (`Object.keys`, which asks a
//! proxy's traps), each value converted to `V` as `AnyTo` converts it. That copy is what std's
//! conversions make; one in the program's own code is to a view type (record_view.rs), a view of
//! the one object, whatever `V` is (#4809), so a write through either name is seen through the
//! other, as in Node. `null`, `undefined` and primitives stay a `TypeError`.

use velt_sema::hir::{DefId, TyId, TyKind};

use super::any::TAG_OBJECT;
use super::any_ready::Ready;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, BlockId, Callee, Const, Operand, Place, Proj, Rvalue, Ty};

/// The hook for a `Record<string, any>`.
const TO_RECORD_ANY: &str = velt_common::std_hook!(any_to_record_any);
/// The hook for a `Record<string, V>` of another `V`.
const TO_RECORD: &str = velt_common::std_hook!(any_to_record);

impl FnLower<'_, '_> {
    /// Where the `any` at `p` (of type `from`, owned) holds an object and `ty` is a record with
    /// string keys: the record built from its entries (module docs) into `out`, then on to
    /// `done`. Any other value goes on in the current block.
    pub(super) fn any_to_record(
        &mut self,
        p: &Place,
        from: TyId,
        ty: TyId,
        out: &Place,
        done: BlockId,
    ) {
        let Some((k, v)) = self.prelude_record(ty) else {
            return;
        };
        if !matches!(self.cx.kind(k), TyKind::Str) {
            return;
        }
        let of_any = v == self.cx.any_ty();
        let name = if of_any { TO_RECORD_ANY } else { TO_RECORD };
        // sema checks the hooks, and adds the member slots of the `any` tables they read, only
        // for a program that may convert to a record (velt_sema `lazy_std::RECORD_HOOKS`);
        // without them the conversion stays the `TypeError`.
        if self.cx.std_hook_live(name).is_none() || self.cx.hir.dyn_members().is_none() {
            return;
        }
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let tag = self.any_tag_of(desc);
        let obj = cint(TAG_OBJECT as i128, Ty::U64);
        let is_obj = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag.clone(), obj));
        // A function is an object too, as in JavaScript: a view type views it (#3507; its own
        // properties are the ones written through `any`, any_fn_props.rs).
        let is_obj = match self.cx.record_view(ty) {
            true => {
                let fun = cint(super::any::TAG_FUNCTION as i128, Ty::U64);
                let is_fn = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, fun));
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, is_obj, is_fn))
            }
            false => is_obj,
        };
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is_obj, yes, no);
        self.switch_to(yes);
        // A view type views the object (record_view.rs): its reads and writes reach the one
        // object, as in Node, with values converted to and from `V` (#4809).
        if self.cx.record_view(ty) {
            self.record_view_make(p, ty, out, done);
            self.switch_to(no);
            return;
        }
        // The hooks borrow the `any` (velt_common's table), which this function owns.
        let arg = ty::Any::arg(self.addr(p.clone()));
        let r = match of_any {
            true => hooks::any_to_record_any(self, arg).emit_std(self),
            false => hooks::any_to_record(self, [v], arg).emit_std(self),
        };
        self.drop_glue(p.clone(), from);
        self.assign(out.clone(), Rvalue::Use(r));
        self.goto(done);
        self.switch_to(no);
    }

    /// A direct call of std's hook `def` (instantiated with `targs`) with the arguments `argv`
    /// as its parameters' modes take them: its result, an owned value this function no longer
    /// drops (the caller moves it on). As `invoke_ready` calls std from glue: a hook that reports
    /// its caller's location reports none there, and an error it throws (a proxy's trap, through
    /// a spread) is uncaught.
    pub(super) fn call_std_hook(
        &mut self,
        def: DefId,
        targs: Vec<TyId>,
        mut argv: Vec<Operand>,
    ) -> Operand {
        let f = match self.panic_loc() {
            None if self.cx.tracks_caller(def) => self.cx.func(super::Work::Tracked(
                def,
                targs.clone(),
                super::srcloc::UNKNOWN_LOC,
            )),
            // Its dictionary comes after its own arguments, before the place for its result
            // (`Cx::with_dict`), which the call adds.
            _ => match self.cx.shared_call(def, &targs, self.mode) {
                Some((f, dict)) => {
                    argv.push(Operand::Const(Const::Static(dict), Ty::Ptr));
                    f
                }
                None => self.cx.func_for_direct(def, targs.clone(), self.mode),
            },
        };
        let (ret, throws) = self.cx.call_sig(def, &targs);
        let r = Ready {
            def,
            targs: targs.clone(),
            ret,
            throws,
        };
        let v = self.finish_ready_call(Callee::Func(f), argv, &r);
        if let Operand::Copy(p) = &v {
            self.take_temp(&p.clone());
        }
        v
    }

    /// Calls std's function `def<targs>` for lowering's own purpose, its result into `dest`. An
    /// error out of it is uncaught, as out of [`call_std_hook`](Self::call_std_hook): with one error
    /// type for all, a function that throws nothing may be one can_throw/ can't tell from one that
    /// does.
    pub(super) fn call_plain(
        &mut self,
        def: DefId,
        targs: Vec<TyId>,
        mut args: Vec<Operand>,
        dest: Option<Place>,
    ) {
        let (ret, throws) = self.cx.call_sig(def, &targs);
        if throws.is_some() {
            let v = self.call_std_hook(def, targs, args);
            if let Some(dest) = dest {
                self.assign(dest, Rvalue::Use(v));
            }
            return;
        }
        let f = self.cx.func_for_direct(def, targs, self.mode);
        let out = self.cx.ret_abi(ret, None).out.is_some();
        match dest {
            Some(dest) if out => {
                let a = self.addr(dest);
                args.push(a);
                self.call(Callee::Func(f), args, None, false);
            }
            dest => self.call(Callee::Func(f), args, dest, false),
        }
    }
}
