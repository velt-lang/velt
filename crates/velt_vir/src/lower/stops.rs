//! The checks that stop the program with a JavaScript error's text, `panic("RangeError: ...")` of std
//! (`"a".repeat(-1)`) and `panic("TypeError: ...")` of the checks velt_sema writes (`r[k].x` of a key
//! `r` doesn't have), as that error, in a program with one error type for all: a `catch` around the
//! check takes it, or it leaves the function (velt_sema
//! thrown_stops.rs says which checks stay stops). Where it can do neither, as in code C calls, the program stops with
//! the text as before.

use velt_sema::hir::{self, ExprKind as E, Lit};
use velt_sema::thrown_stops::{stays_stop, thrown_stop};

use super::FnLower;
use crate::vir::{Ty, STR_AGG};

impl FnLower<'_, '_> {
    /// `panic(msg)` thrown as the error it names (module docs), ending the block; `false`, with
    /// nothing emitted, where it is a stop.
    pub(super) fn throw_stop(&mut self, msg: &hir::Expr) -> bool {
        if self.cx.hir.types().one_error.is_none() || self.dead() {
            return false;
        }
        let name = (self.cx.cur_def).map_or("", |d| self.cx.fn_def(d).name.as_str());
        let Some(text) = thrown_stop(msg).filter(|_| !stays_stop(name)) else {
            return false;
        };
        // (Std's code hands it on too.)
        let routes = std::mem::replace(&mut self.cast_routes, true);
        let thrown = match (&msg.kind, text.strip_prefix("TypeError: ")) {
            // A symbol key shows as Node writes it (`panic_lit`).
            (E::Lit(Lit::Str(_)), Some(text)) => {
                self.throw_type_error(&text.replace('\u{ffff}', ""))
            }
            _ => self.throw_stop_text(msg),
        };
        self.cast_routes = routes;
        thrown
    }

    /// `throw_stop` of a message made at run time, or a `RangeError`'s.
    fn throw_stop_text(&mut self, msg: &hir::Expr) -> bool {
        let Some((_, te)) = self.type_error_routed() else {
            return false;
        };
        let Some(h) = self
            .cx
            .std_hook_if_loaded(velt_common::std_hook!(stop_error))
        else {
            return false;
        };
        let text = self.consume(msg);
        let text = self.operand_addr(text, Ty::Agg(STR_AGG));
        self.call_type_error(h, vec![text], te);
        true
    }
}
