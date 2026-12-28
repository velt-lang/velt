//! Checks of the compiler's own: is every function called through a value or a table by the form it
//! has? The form is its parameters and how its result comes back, so also whether it says that it
//! throws: a caller that expects a value or an error of a function that gives the value alone reads
//! what was in memory before. The verifier compares a call with the function it names; it can't for
//! code read out of a value or a table, as VIR's code pointers have no type.
//!
//! - **Stored forms.** Where code is put in a function value or in the slot of a table, lowering
//!   notes the function and the form its callers use: of a value by the value's type, of a slot by
//!   the calls through it. Once every function is built, each is compared with the function's own
//!   form ([`Cx::check_forms`]). A closure that is only ever called by its constant's name is no
//!   value of its type and is left out. In a compiler built for debugging, and with
//!   `VELT_CAN_THROW=strict`.
//! - **The tag.** With `VELT_CAN_THROW=strict` alone (the goldens), a call whose result is a value or
//!   an error writes a tag that is neither before it, and stops the program when that is still there
//!   after it. That sees every callee on a path that runs, whatever says its form: each such call goes
//!   by `finish_call`, but for a C callback's (c_callback.rs), which has it too, and those of a function
//!   known by its name (entry.rs, glue/thunk.rs), which the verifier compares.
//!
//! A function lowered twice in a pass (late_answers.rs) notes the same forms: how values are held and
//! what throws stay as they were for the whole pass.

use rustc_hash::FxHashMap;
use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::glue::SlotKey;
use super::operand::proj;
use super::{can_throw, cint, ice, Cx, FnLower};
use crate::vir::{self, BinOp, Const, FuncId, Function, Operand, Place, Proj, Rvalue, Ty};

/// The tag of a result that no function has written.
const NEITHER: i128 = 0xA5;

/// The parameters of a function and what it returns, as VIR has them.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) struct Form {
    params: Vec<Ty>,
    ret: Ty,
}

/// A slot of tables that calls go through.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum Slot {
    /// Of an interface (its arguments), and of a generic one the call's own type arguments.
    Iface(SlotKey, Vec<TyId>),
    /// Of the class that has the slot first.
    Class(TyId, u32),
}

/// What lowering noted of the functions in values and tables, and of the calls through tables.
#[derive(Default)]
pub(super) struct Forms {
    values: FxHashMap<(FuncId, Form), &'static str>,
    entries: FxHashMap<Slot, Vec<FuncId>>,
    calls: FxHashMap<Slot, Vec<Form>>,
}

fn checked() -> bool {
    cfg!(debug_assertions) || can_throw::strict()
}

impl Cx<'_> {
    /// The form of code called with an environment or a receiver before `args` that returns `ret` or
    /// throws `throws`.
    fn form(&mut self, args: &[TyId], ret: TyId, throws: Option<TyId>) -> Form {
        let mut params = vec![Ty::Ptr];
        params.extend(args.iter().filter_map(|&t| match self.ty(t) {
            Ty::Unit => None,
            Ty::Agg(_) => Some(Ty::Ptr),
            scalar => Some(scalar),
        }));
        let abi = self.ret_abi(ret, throws);
        params.extend(abi.out.map(|_| Ty::Ptr));
        Form {
            params,
            ret: abi.ret,
        }
    }

    /// `code` is the entry of slot `key` of an interface, at the slot's own type arguments `margs`.
    pub(super) fn note_iface_entry(&mut self, key: SlotKey, margs: &[TyId], code: FuncId) {
        if checked() {
            let slot = Slot::Iface(self.slot_key(key), margs.to_vec());
            self.forms.entries.entry(slot).or_default().push(code);
        }
    }

    /// `code` is the entry of slot `slot` of the table of class `cls`.
    pub(super) fn note_class_entry(&mut self, cls: TyId, slot: u32, code: FuncId) {
        if checked() {
            let slot = self.first_with(cls, slot);
            self.forms.entries.entry(slot).or_default().push(code);
        }
    }

    /// Slot `slot` of class `cls`, by the class that has it first.
    fn first_with(&mut self, cls: TyId, slot: u32) -> Slot {
        let classes = self.self_and_bases(cls);
        let first = classes.into_iter().rev().find(|&c| match self.kind(c) {
            TyKind::Adt(d, _) => self.adt_def(d).vtable.len() > slot as usize,
            _ => false,
        });
        Slot::Class(first.unwrap_or(cls), slot)
    }

    /// Stops the compiler where a function in a value or a table has another form than its callers use.
    pub(super) fn check_forms(&self) {
        if let Some(wrong) = self.forms.wrong(&self.funcs) {
            ice(wrong);
        }
    }
}

impl Forms {
    /// The first function of `funcs` that has another form than its callers use, in words.
    fn wrong(&self, funcs: &[Option<Function>]) -> Option<String> {
        let values = self
            .values
            .iter()
            .map(|((f, form), what)| (*f, form, (*what).to_string()));
        let slots = self.calls.iter().flat_map(|(slot, forms)| {
            let entries = self.entries.get(slot).into_iter().flatten();
            entries.flat_map(move |f| {
                forms
                    .iter()
                    .map(move |form| (*f, form, format!("{slot:?}")))
            })
        });
        values.chain(slots).find_map(|(f, form, by)| {
            let f = funcs[f.0 as usize].as_ref()?;
            (f.params != form.params || f.ret != form.ret).then(|| {
                format!(
                    "`{}` takes {:?} and returns {:?}, and is called as {:?} to {:?} ({by})",
                    f.symbol, f.params, f.ret, form.params, form.ret
                )
            })
        })
    }
}

impl FnLower<'_, '_> {
    /// `code` is put in a function value of type `ty`, as `what` says.
    pub(super) fn note_value(&mut self, code: &Operand, ty: TyId, what: &'static str) {
        if checked() {
            self.note_form(code, ty, what, false);
        }
    }

    /// `by_place`: it is given each argument's address.
    fn note_form(&mut self, code: &Operand, ty: TyId, what: &'static str, by_place: bool) {
        // By its canonical type, which says whether its values throw.
        let ty = self.sub(ty);
        let (
            Operand::Const(Const::Func(f), _),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            },
        ) = (code, self.cx.kind(ty))
        else {
            return;
        };
        let throws = self.cx.error_ty(Some(throws));
        let mut form = self.cx.form(&params, ret, throws);
        if by_place {
            form.params.iter_mut().for_each(|p| *p = Ty::Ptr);
        }
        self.cx.forms.values.insert((*f, form), what);
    }

    /// [`Self::note_value`] of the code of closure `def`.
    pub(super) fn note_closure_code(&mut self, def: DefId, code: &Operand, ty: TyId) {
        if checked() && !self.cx.only_called(def) {
            let targs = self.targs.clone();
            // A lock gives its value by its address to its callback, whatever the type.
            if self.cx.by_ref_param(def, &targs) {
                return self.note_form(code, ty, "a lock's callback", true);
            }
            self.note_value(code, ty, "a closure");
        }
    }

    /// A call through slot `slot` of the interface value type `dty`, at the call's own type arguments
    /// `margs`, with `args` after the receiver.
    pub(super) fn note_iface_call(
        &mut self,
        (dty, slot): (TyId, u32),
        margs: &[TyId],
        args: &[hir::Expr],
        gives: (TyId, Option<TyId>),
    ) {
        if !checked() {
            return;
        }
        if let TyKind::Dyn(iface, iargs) = self.cx.kind(dty) {
            let key = self.cx.slot_key((iface, iargs, slot));
            self.note_call(Slot::Iface(key, margs.to_vec()), args, gives);
        }
    }

    /// A call through slot `slot` of the table of class `cls`, with `args` after the receiver.
    pub(super) fn note_class_call(
        &mut self,
        (cls, slot): (TyId, u32),
        args: &[hir::Expr],
        gives: (TyId, Option<TyId>),
    ) {
        if checked() {
            let slot = self.cx.first_with(cls, slot);
            self.note_call(slot, args, gives);
        }
    }

    fn note_call(&mut self, slot: Slot, args: &[hir::Expr], (ret, throws): (TyId, Option<TyId>)) {
        let types: Vec<TyId> = args.iter().map(|a| self.sub(a.ty)).collect();
        // The elements of a tuple are arguments of their own, and one that never comes is none.
        if self.spread_last || self.dead() || types.iter().any(|&t| self.cx.is_never(t)) {
            return;
        }
        let form = self.cx.form(&types, ret, throws);
        let forms = self.cx.forms.calls.entry(slot).or_default();
        if !forms.contains(&form) {
            forms.push(form);
        }
    }

    /// Before a call that writes a value or an error to `res`: a tag that is neither.
    pub(super) fn tag_neither(&mut self, res: vir::Local, throws: Option<TyId>) {
        if throws.is_some() && can_throw::strict() && !self.dead() {
            let tag = proj(&Place::local(res), Proj::Field(0));
            self.assign(tag, Rvalue::Use(cint(NEITHER, Ty::U8)));
        }
    }

    /// After the call: stops the program where its function wrote no tag.
    pub(super) fn tag_written(&mut self, res: vir::Local, throws: Option<TyId>) {
        if throws.is_none() || !can_throw::strict() || self.dead() {
            return;
        }
        let tag = Operand::Copy(proj(&Place::local(res), Proj::Field(0)));
        let odd = Rvalue::Binary(BinOp::Gt, tag, cint(1, Ty::U8));
        let odd = self.rvalue_temp(Ty::Bool, odd);
        let (none, written) = (self.new_block(), self.new_block());
        self.branch(odd, none, written);
        self.switch_to(none);
        self.panic_msg("a call that may throw gave neither a value nor an error (can_throw)");
        self.switch_to(written);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vir::Linkage;

    /// A function that gives a number, in a value and in a slot whose callers expect a number or an
    /// error of it.
    #[test]
    fn a_function_called_by_another_form_is_found() {
        let form = |params: &[Ty], ret| Form {
            params: params.to_vec(),
            ret,
        };
        let own = form(&[Ty::Ptr, Ty::F64], Ty::F64);
        let throws = form(&[Ty::Ptr, Ty::F64, Ty::Ptr], Ty::Unit);
        let f = Function::new("f".into(), own.params.clone(), own.ret, Linkage::Internal);
        let (funcs, id) = (vec![Some(f)], FuncId(0));
        for (called, wrong) in [(&own, false), (&throws, true)] {
            let mut value = Forms::default();
            value.values.insert((id, called.clone()), "a closure");
            assert_eq!(value.wrong(&funcs).is_some(), wrong, "a value: {called:?}");
            let slot = Slot::Class(TyId(1), 2);
            let mut table = Forms::default();
            table.entries.insert(slot.clone(), vec![id]);
            assert_eq!(table.wrong(&funcs), None, "a slot no call goes through");
            table.calls.insert(slot, vec![called.clone()]);
            assert_eq!(table.wrong(&funcs).is_some(), wrong, "a slot: {called:?}");
        }
    }
}
