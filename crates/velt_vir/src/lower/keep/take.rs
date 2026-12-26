//! A function lowered elsewhere, by what it asked and told there (record.rs), taken over into this
//! pass: from another build (its names are texts) or from a context that lowered it beside this
//! one (its names are that context's numbers). Where the numbers come from is the caller's
//! ([`Ids`]); that its answers are the same here, and that this pass is told what it told, is the
//! same for both.

use velt_sema::hir::{DefId, TyId};

use super::Unsay;
use crate::lower::record::{Asked, Said};
use crate::lower::{Cx, FuncId, VtableKey};

/// What a record names things by, as this pass does.
pub(in crate::lower) trait Ids {
    /// `s` with this pass's numbers: made here where nobody asked for them yet, as asking for
    /// them does. `None` when it has none here.
    fn here(&mut self, cx: &mut Cx, s: &Said) -> Option<Said>;

    /// Is `now`, the answer here, what `was` is there? A number that `was` names and the caller
    /// doesn't know yet is the one `now` has in its place.
    fn same(&mut self, cx: &mut Cx, was: &Said, now: &Said) -> bool;
}

/// Why a function can't be taken over.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(in crate::lower) enum Why {
    /// It is lowered in every build (`Asked::own`).
    Own(&'static str),
    /// A question is about something that isn't here, or can't be asked again.
    Asks(&'static str),
    /// A question has another answer here.
    Differs(&'static str),
    /// It told something that can't be told here.
    Tells(&'static str),
    /// Its code names something that has no number here: this.
    Code(String),
}

/// The questions that number what they are asked about, in the order it is asked: asking is what
/// puts it there.
const COUNTED: &[&str] = &["generic_slot", "number"];

/// Does an answer name something by a number of the context it was given in?
fn numbered(is: &Said) -> bool {
    match is {
        Said::Agg(_) | Said::Func(_) => true,
        Said::List(l) => l.iter().any(numbered),
        _ => false,
    }
}

impl Cx<'_> {
    /// Takes over the function `fid` from its record: asks what it asked, in its order, up to the
    /// first answer that differs, then tells the pass what it told. With an error it has to be lowered:
    /// it tells the same again where a part was told already; what asking made (a layout, a frame) is what lowering it asks for
    /// too. `one_program`: the record is of this very pass of this program.
    pub(in crate::lower) fn take_over(
        &mut self,
        fid: FuncId,
        asked: &Asked,
        one_program: bool,
        ids: &mut dyn Ids,
    ) -> Result<(), Why> {
        if let Some((why, _)) = asked.own {
            return Err(Why::Own(why));
        }
        for (what, of, is) in asked.questions.iter() {
            // Two contexts of one pass know the same of the program, so another answer than there is
            // none; what the layouts and functions it names are here is asked.
            if one_program && !numbered(is) && !COUNTED.contains(what) {
                continue;
            }
            let of = ids.here(self, of).ok_or(Why::Asks(what))?;
            let now = self.ask_again(what, &of).ok_or(Why::Asks(what))?;
            if !ids.same(self, is, &now) {
                return Err(Why::Differs(what));
            }
        }
        // All of it has to have a name here before the first is told.
        let mut told = Vec::with_capacity(asked.told.len());
        for (what, of) in asked.told.iter() {
            told.push((*what, ids.here(self, of).ok_or(Why::Tells(what))?));
        }
        for (what, of) in told {
            self.tell_again(fid, what, &of).ok_or(Why::Tells(what))?;
        }
        Ok(())
    }

    /// `fid` tells `what` about `of` (record.rs `told_field`, `named`).
    pub(super) fn tell_again(&mut self, fid: FuncId, what: &str, of: &Said) -> Option<()> {
        match what {
            // With a number it is there, or in the queue.
            "callee" => return FuncId::unsay(of).map(|_| ()),
            "table" => {
                self.vtable(VtableKey::unsay(of)?);
            }
            "table mark" => {
                self.table_mark(TyId::unsay(of)?);
            }
            "cycle_desc" => {
                self.cycle_desc(TyId::unsay(of)?);
            }
            "display" => {
                self.class_display(DefId::unsay(of)?);
            }
            "module" => {
                self.module_desc();
            }
            "generator" => {
                let (def, targs) = <(DefId, Vec<TyId>)>::unsay(of)?;
                let info = self.async_info(def, &targs)?;
                self.gen_table(def, &targs, &info);
            }
            // Its variables' types, which the program describes (`Program::debug_types`).
            "debug_type" => {
                self.debug_ty(TyId::unsay(of)?);
            }
            "dispatches" => {
                let (slot, iface) = <(i128, DefId)>::unsay(of)?;
                self.demand_iface_glue(slot, iface);
            }
            "class_glue" => {
                let (slot, class) = <(i128, DefId)>::unsay(of)?;
                self.demand_class_glue(slot, class);
                self.glue_slots.used_by(fid, slot, class);
            }
            "c_fn" => return self.note_c_fn(DefId::unsay(of)?),
            "unique_param" => {
                let (i, t) = <(u32, TyId)>::unsay(of)?;
                self.unique_params.push((fid, i, t));
            }
            "by_ref_param" => {
                self.by_ref_params.insert(Unsay::unsay(of)?);
            }
            "app_fn_value" => {
                self.app_fn_values.insert(FuncId::unsay(of)?.0);
            }
            "rest_closure" => {
                self.rest_closures.insert(DefId::unsay(of)?);
            }
            "heap_hook" => self.lower_heap_hook(&String::unsay(of)?),
            "sched" => self.sched_does(crate::lower::sched::doing(&String::unsay(of)?)?),
            "closure_parent" => {
                let (closure, parent, read) = <(DefId, Option<DefId>, bool)>::unsay(of)?;
                self.closure_parents.insert(closure, (parent, read));
            }
            _ => return self.facts.tell(what, of),
        }
        Some(())
    }
}
