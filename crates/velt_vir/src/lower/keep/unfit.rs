//! The kept functions that aren't right for the whole program ([`super::versions::KeptFunctions::unfit`]).

use super::versions::{Keeper, PassEnd};
use crate::lower::{late_answers, Cx};
use crate::vir::Function;

impl Keeper {
    /// Every function of the pass is there: those whose kept version isn't right after all are
    /// lowered. What they asked and told is what the version did, so nothing else changes.
    pub(in crate::lower) fn lower_unfit(&self, cx: &mut Cx) {
        let funcs: Option<Vec<&Function>> = cx.funcs.iter().map(Option::as_ref).collect();
        let Some(funcs) = funcs else { return };
        let mut taken: Vec<_> = self
            .taken
            .borrow()
            .iter()
            .map(|(f, t)| (*f, t.id))
            .collect();
        if taken.is_empty() {
            return;
        }
        taken.sort_unstable_by_key(|(f, _)| f.0);
        let unfit = self.from.unfit(&PassEnd {
            funcs,
            statics: &cx.statics,
            taken,
        });
        for f in unfit {
            let work = cx.works.as_ref().and_then(|w| w.get(&f)).cloned();
            // The state of a poll function is what others were lowered with, so it stays as it is. That
            // is right as poll functions are called through their address only, so nothing is known of
            // what they are passed. One called directly could be left here with facts that no longer
            // hold: each such build would find that before it optimizes, and start over without the
            // store. If that day comes, it needs an answer here.
            let Some(work) = work.filter(|w| !late_answers::polls(w)) else {
                continue;
            };
            self.taken.borrow_mut().remove(&f);
            self.times.borrow_mut().unfit += 1;
            cx.funcs[f.0 as usize] = None;
            cx.build_now(f, &work);
        }
        cx.build_asked_for();
    }
}
