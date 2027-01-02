//! Checks of the compiler's own: is every function called through a value or a table by the form it
//! has? The form is its parameters and how its result comes back, so also whether it says that it
//! throws: a caller that expects a value or an error of a function that gives the value alone reads
//! what was in memory before. The verifier compares a call with the function it names; it can't for
//! code read out of a value or a table, as VIR's code pointers have no type.
//!
//! - **Stored forms.** Where code is put in a function value or in the slot of a table, lowering
//!   notes the function and the form its callers use: of a value by the value's type, of a slot by
//!   the calls through it. Once every function is built, each is compared with the function's own
//!   form ([`Cx::wrong_form`]). A closure that is only ever called by its constant's name is no
//!   value of its type and is left out. In every build: one that differs is an error.
//! - **The tag.** With `VELT_CAN_THROW=strict` alone (the goldens), a call whose result is a value or
//!   an error writes a tag that is neither before it, and stops the program when that is still there
//!   after it. That sees every callee on a path that runs, whatever says its form: each such call goes
//!   by `finish_call`, but for a C callback's (c_callback.rs), which has it too, and those of a function
//!   known by its name (entry.rs, glue/thunk.rs), which the verifier compares.
//!
//! A function lowered twice, for a late answer or in the next version of `velt dev`, says what its new
//! code does alone. Such a version compares what has to do with the functions that were built again.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};
use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::glue::{SlotKey, VtableKey};
use super::operand::proj;
use super::work_defs::work_def;
use super::{can_throw, cint, Cx, FnLower};
use crate::refusing::refuse;
use crate::vir::{
    self, AggLayout, BinOp, Const, FuncId, Function, Operand, Place, Proj, Rvalue, Ty,
};

/// What to do about a function of another form.
const REPORT: &str =
    "please report it, with the program if you can: https://github.com/velt-lang/velt/issues";

/// The tag of a result that no function has written.
const NEITHER: i128 = 0xA5;

/// The parameters of a function and what it returns, as VIR has them.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) struct Form {
    params: Vec<Ty>,
    ret: Ty,
    /// What is behind the pointer to the result: a value alone and one or an error have the same
    /// parameters.
    out: Option<Ty>,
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
    /// What the code of each function says (`None`: of code built outside every function's). Gone
    /// when that function is lowered again, whose new code says it with the answers of then.
    said: FxHashMap<Option<FuncId>, Said>,
    /// What each function writes behind the pointer to its result.
    outs: FxHashMap<FuncId, Ty>,
    /// The functions in each slot, with the table each is in, of one that may be there for a
    /// conversion alone. Tables are made once.
    entries: FxHashMap<Slot, Vec<(FuncId, Option<VtableKey>)>>,
    /// The tables that code or data names.
    asked: FxHashSet<VtableKey>,
    /// The tables in another one's, for a value of the first interface converted to the second: a
    /// table has one for each interface that values of its own are converted to anywhere, also at type
    /// arguments no conversion has. Nothing reads such a one, whose functions may have any form.
    converts: Vec<(VtableKey, (TyId, TyId))>,
    /// The table asked for next is one of those.
    converting: bool,
    /// How many tables were read when all was compared last.
    read: usize,
}

#[derive(Default)]
struct Said {
    values: FxHashMap<(FuncId, Form), &'static str>,
    calls: FxHashSet<(Slot, Form)>,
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
            out: abi.out,
        }
    }

    /// The function being lowered writes its result as an `out`.
    pub(super) fn note_out(&mut self, out: Ty) {
        if let Some(f) = self.cur_func {
            self.forms.outs.insert(f, out);
        }
    }

    /// `code` is the entry of slot `key` of an interface, at the slot's own type arguments `margs`.
    /// `table`: the table it is in, if that may be there for a conversion alone.
    pub(super) fn note_iface_entry(
        &mut self,
        key: SlotKey,
        margs: &[TyId],
        code: FuncId,
        table: Option<VtableKey>,
    ) {
        let slot = Slot::Iface(self.slot_key(key), margs.to_vec());
        let entries = self.forms.entries.entry(slot).or_default();
        entries.push((code, table));
    }

    /// The table `key` is asked for, by code, or by another table's conversion
    /// ([`Self::note_conversion`]).
    pub(super) fn note_table(&mut self, key: VtableKey) {
        if !std::mem::take(&mut self.forms.converting) {
            self.forms.asked.insert(key);
        }
    }

    /// The next table asked for is `target`, in the table `of`: for a value of the interface of `of`
    /// that is converted to the target's.
    pub(super) fn note_conversion(&mut self, of: VtableKey, target: VtableKey) {
        if let (VtableKey::Impl(i, ty), VtableKey::Impl(j, _)) = (of, target) {
            let pair = (self.impl_iface_ty(i, ty), self.impl_iface_ty(j, ty));
            self.forms.converts.push((target, pair));
            self.forms.converting = true;
        }
    }

    /// `code` is the entry of slot `slot` of the table of class `cls`.
    pub(super) fn note_class_entry(&mut self, cls: TyId, slot: u32, code: FuncId) {
        let slot = self.first_with(cls, slot);
        let entries = self.forms.entries.entry(slot).or_default();
        entries.push((code, None));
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

    /// The error where a function in a value or a table has another form than its callers use, which
    /// is a fault of the compiler's. A build by units is lowered again from a whole check first
    /// (`crate::refusing`). `built`: the functions that were built since all was compared (`velt dev`'s
    /// next version), where not all are to be.
    pub(super) fn wrong_form(&mut self, built: Option<&FxHashSet<FuncId>>) -> Option<Diagnostic> {
        let converted = (self.forms.converts.iter())
            .filter(|(_, (from, to))| self.converts_iface(*from, *to))
            .map(|(table, _)| *table);
        let read: FxHashSet<VtableKey> =
            converted.chain(self.forms.asked.iter().copied()).collect();
        // One more table that is read has functions in it that nobody was asked about.
        let built = built.filter(|_| self.forms.read == read.len());
        self.forms.read = read.len();
        let (func, words) = self.forms.wrong(&self.funcs, &self.aggs, &read, built)?;
        refuse(&words);
        let mut work = self.work_map.iter().filter(|(_, id)| **id == func);
        let def = work.find_map(|(work, _)| work_def(work));
        let def = def.map(|d| self.fn_def(d));
        // A function without a name is written in the one its name begins with.
        let name = def.map_or("", |f| f.name.as_str());
        let what = match name.split_once("::{closure#") {
            Some((of, _)) => format!("a function written in `{of}`"),
            None => format!("`{name}`"),
        };
        let message = format!(
            "{what} would be called in another way than it is made: a fault in velt, not in this program"
        );
        let span = def.map_or(Span::DUMMY, |f| f.span);
        Some(
            Diagnostic::error(message, span)
                .with_note(REPORT)
                .with_note(words),
        )
    }
}

/// Do `a` and `b` lie the same way in memory, whatever they are called?
fn same_layout(aggs: &[AggLayout], a: Ty, b: Ty) -> bool {
    let (Ty::Agg(x), Ty::Agg(y)) = (a, b) else {
        return a == b;
    };
    let (x, y) = (&aggs[x.0 as usize], &aggs[y.0 as usize]);
    let mut fields = x.fields.iter().zip(&y.fields);
    a == b
        || (x.size, x.align, x.fields.len()) == (y.size, y.align, y.fields.len())
            && fields.all(|(f, g)| f.1 == g.1 && same_layout(aggs, f.0, g.0))
}

impl Forms {
    /// `f` is lowered, for the first time or again: what its code said before is no longer said.
    pub(super) fn start(&mut self, f: FuncId) {
        self.said.remove(&Some(f));
        self.outs.remove(&f);
    }

    /// The first function of `funcs` that has another form than its callers use, and both forms in words.
    /// `read`: the tables that something reads. `built`: only where one of these calls or is called.
    fn wrong(
        &self,
        funcs: &[Option<Function>],
        aggs: &[AggLayout],
        read: &FxHashSet<VtableKey>,
        built: Option<&FxHashSet<FuncId>>,
    ) -> Option<(FuncId, String)> {
        let is_built = |f: &FuncId| built.is_none_or(|b| b.contains(f));
        let slots: Option<FxHashSet<&Slot>> = built.map(|_| {
            let mut entries = self.entries.iter();
            let of = entries
                .by_ref()
                .filter(|(_, fns)| fns.iter().any(|(f, _)| is_built(f)));
            of.map(|(slot, _)| slot).collect()
        });
        let layout = |t: Ty| match t {
            Ty::Agg(a) => Some(&aggs[a.0 as usize]),
            _ => None,
        };
        let differs = |f: FuncId, form: &Form| {
            let out = (self.outs.get(&f).copied(), form.out);
            let apart = matches!(out, (Some(has), Some(wants)) if !same_layout(aggs, has, wants));
            let f = funcs[f.0 as usize].as_ref()?;
            (f.params != form.params || f.ret != form.ret || apart).then_some((f, out.0))
        };
        let words =
            |(f, out): (&Function, Option<Ty>), form: &Form, by: &dyn std::fmt::Debug| {
                let name = |t: Option<Ty>| t.and_then(layout).map_or("", |a| a.name.as_str());
                format!(
                "`{}` takes {:?} and returns {:?} {}, and is called as {:?} to {:?} {} ({by:?})",
                f.symbol, f.params, f.ret, name(out), form.params, form.ret, name(form.out)
            )
            };
        self.said.iter().find_map(|(by, said)| {
            let all = built.is_none() || by.as_ref().is_some_and(is_built);
            let mut values = (said.values.iter()).filter(|((f, _), _)| all || is_built(f));
            let value = values
                .find_map(|((f, form), what)| Some((*f, words(differs(*f, form)?, form, what))));
            let of = |slot: &Slot| all || slots.as_ref().is_some_and(|s| s.contains(slot));
            let some = all || slots.as_ref().is_some_and(|s| !s.is_empty());
            value.or_else(|| {
                let mut calls = (said.calls.iter()).filter(|(slot, _)| some && of(slot));
                calls.find_map(|(slot, form)| {
                    let mut entries = self.entries.get(slot).into_iter().flatten();
                    entries.find_map(|(f, table)| {
                        table.is_none_or(|t| read.contains(&t)).then_some(())?;
                        Some((*f, words(differs(*f, form)?, form, slot)))
                    })
                })
            })
        })
    }
}

impl FnLower<'_, '_> {
    /// `code` is put in a function value whose callers go by the type `ty`, as `what` says.
    pub(super) fn note_value(&mut self, code: &Operand, ty: TyId, what: &'static str) {
        self.note_form(code, ty, what, false);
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
        let by = self.cx.cur_func;
        let said = self.cx.forms.said.entry(by).or_default();
        said.values.insert((*f, form), what);
    }

    /// [`Self::note_value`] of the code of closure `def`.
    pub(super) fn note_closure_code(&mut self, def: DefId, code: &Operand, ty: TyId) {
        if !self.cx.only_called(def) {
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
        let slot = self.cx.first_with(cls, slot);
        self.note_call(slot, args, gives);
    }

    fn note_call(&mut self, slot: Slot, args: &[hir::Expr], (ret, throws): (TyId, Option<TyId>)) {
        let types: Vec<TyId> = args.iter().map(|a| self.sub(a.ty)).collect();
        // The elements of a tuple are arguments of their own, and one that never comes is none.
        if self.spread_last || self.dead() || types.iter().any(|&t| self.cx.is_never(t)) {
            return;
        }
        let form = self.cx.form(&types, ret, throws);
        let by = self.cx.cur_func;
        let said = self.cx.forms.said.entry(by).or_default();
        said.calls.insert((slot, form));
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
thread_local! {
    /// A function that makes a value of itself leaves out the adapter to the form of its type
    /// (`FnLower::closure_sibling`): a fault, for the test of what is said of one.
    pub(crate) static LEAVE_OUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vir::{AggId, Linkage};

    /// A function that gives a number, in a value and in a slot whose callers expect a number or an
    /// error of it, and one that gives a text by its address where they expect a text or an error.
    #[test]
    fn a_function_called_by_another_form_is_found() {
        let agg = |size, field| AggLayout {
            name: format!("of {size}"),
            size,
            align: 8,
            fields: vec![(field, 0)],
        };
        let part = |n| Ty::Agg(AggId(n));
        let aggs = [
            agg(24, part(3)),
            agg(32, part(3)),
            agg(24, part(4)),
            agg(8, Ty::U64),
            agg(8, Ty::U64),
        ];
        let of = |n| Some(Ty::Agg(AggId(n)));
        let form = |params: &[Ty], ret, out| Form {
            params: params.to_vec(),
            ret,
            out,
        };
        let number = form(&[Ty::Ptr, Ty::F64], Ty::F64, None);
        let number_or = form(&[Ty::Ptr, Ty::F64, Ty::Ptr], Ty::Unit, of(1));
        let text = form(&[Ty::Ptr, Ty::Ptr], Ty::Unit, of(0));
        let same_text = form(&[Ty::Ptr, Ty::Ptr], Ty::Unit, of(2));
        let text_or = form(&[Ty::Ptr, Ty::Ptr], Ty::Unit, of(1));
        for (own, called, wrong) in [
            (&number, &number, false),
            (&number, &number_or, true),
            (&text, &text, false),
            (&text, &same_text, false),
            (&text, &text_or, true),
        ] {
            let f = Function::new("f".into(), own.params.clone(), own.ret, Linkage::Internal);
            let (funcs, id, by) = (vec![Some(f)], FuncId(0), FuncId(7));
            let outs: FxHashMap<_, _> = own.out.map(|out| (id, out)).into_iter().collect();
            let forms = || Forms {
                outs: outs.clone(),
                ..Forms::default()
            };
            let mut value = forms();
            let said = value.said.entry(Some(by)).or_default();
            said.values.insert((id, called.clone()), "a closure");
            let found = value.wrong(&funcs, &aggs, &FxHashSet::default(), None);
            assert_eq!(found.is_some(), wrong, "a value: {called:?}");
            for (built, asked) in [(id, true), (by, true), (FuncId(8), false)] {
                let built = [built].into_iter().collect();
                let found = value.wrong(&funcs, &aggs, &FxHashSet::default(), Some(&built));
                assert_eq!(found.is_some(), wrong && asked, "{built:?} was built again");
            }
            value.start(by);
            assert_eq!(
                value.wrong(&funcs, &aggs, &FxHashSet::default(), None),
                None,
                "said by code there is no more"
            );
            let key = VtableKey::Class(TyId(1));
            let none = FxHashSet::default();
            let slot = Slot::Class(TyId(1), 2);
            let mut table = forms();
            table.entries.insert(slot.clone(), vec![(id, None)]);
            assert_eq!(
                table.wrong(&funcs, &aggs, &none, None),
                None,
                "a slot no call goes through"
            );
            let said = table.said.entry(Some(by)).or_default();
            said.calls.insert((slot.clone(), called.clone()));
            let found = table.wrong(&funcs, &aggs, &none, None);
            assert_eq!(found.is_some(), wrong, "a slot: {called:?}");
            for (built, asked) in [(id, true), (by, true), (FuncId(8), false)] {
                let built = [built].into_iter().collect();
                let found = table.wrong(&funcs, &aggs, &none, Some(&built));
                assert_eq!(found.is_some(), wrong && asked, "{built:?} was built again");
            }
            table.entries.insert(slot, vec![(id, Some(key))]);
            let unread = table.wrong(&funcs, &aggs, &none, None);
            assert_eq!(
                unread, None,
                "of a table that is there for a conversion nobody makes"
            );
            let found = table.wrong(&funcs, &aggs, &[key].into_iter().collect(), None);
            assert_eq!(
                found.is_some(),
                wrong,
                "of a table that is read: {called:?}"
            );
        }
    }
}
