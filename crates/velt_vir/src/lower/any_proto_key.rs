//! `__proto__` as a key of a value held as `any` (#6516). A record may have it as an own key, which
//! is one like any other (any_record.rs). Of an object without that key it names the prototype,
//! which is no value here yet: a write that would not change it does nothing, as in JavaScript, and
//! what isn't supported is an error a `catch` may take, since `o[k]` may meet such a key at run time.

use super::any::{TAG_FUNCTION, TAG_NULL, TAG_OBJECT};
use super::any_member::{ST_OK, ST_UNSUPPORTED};
use super::operand::proj;
use super::FnLower;
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// `o.__proto__ = v` where `o` has no such key: only an object or `null` sets the prototype, which
    /// comes later; the write of any other value does nothing, as in JavaScript (#6516). Continues
    /// in the block for another key.
    pub(super) fn any_set_proto(&mut self, key: vir::Local, v: vir::Local) {
        let next = self.on_key(key, "__proto__");
        let any = self.cx.any_ty();
        let held = Operand::Copy(self.any_out(v));
        let (_, desc) = self.any_parts(held, any);
        let tag = self.any_tag_of(desc);
        let (sets, nothing) = (self.new_block(), self.new_block());
        self.terminate(Terminator::Switch {
            value: tag,
            cases: [TAG_NULL, TAG_FUNCTION, TAG_OBJECT]
                .map(|t| (t as i128, sets))
                .to_vec(),
            default: nothing,
        });
        self.switch_to(sets);
        self.any_set_refuse(v, ST_UNSUPPORTED);
        self.switch_to(nothing);
        self.any_set_refuse(v, ST_OK);
        self.switch_to(next);
    }

    /// `o.toString = v` and the other names every object inherits (#8437), where `o` is of a type `ty`
    /// that keeps added keys: a key like any other. Not a function, which JavaScript calls where it
    /// makes the object a text or a number: on in the current block.
    pub(super) fn any_set_own_proto(
        &mut self,
        (data, key, v): (vir::Local, vir::Local, vir::Local),
        ty: velt_sema::hir::TyId,
    ) {
        let any = self.cx.any_ty();
        let held = Operand::Copy(self.any_out(v));
        let (_, desc) = self.any_parts(held, any);
        let tag = self.any_tag_of(desc);
        let function = Rvalue::Binary(BinOp::Eq, tag, super::cint(TAG_FUNCTION as i128, Ty::U64));
        let function = self.rvalue_temp(Ty::Bool, function);
        let (refused, kept) = (self.new_block(), self.new_block());
        self.branch(function, refused, kept);
        self.switch_to(kept);
        self.extras_set((data, key, v), ty);
        self.switch_to(refused);
    }

    /// What isn't supported of the member `key` is a `TypeError` for the `catch` that takes one, as
    /// `o[k]` may meet any key at run time: `__proto__` (#6516), `constructor`, a method's name. Where
    /// none does, nothing is emitted, and what comes next stops the program.
    pub(super) fn throw_refused_key(&mut self, before: &str, key: &Operand, after: &str) {
        if self.other_key {
            return;
        }
        let head = before.trim_start_matches("TypeError: ");
        self.refusing_an_any(|lw| {
            if lw.type_error_routed().is_some() {
                lw.throw_type_error_key(head, (key, None), after);
            }
        });
    }

    /// The `TypeError` `text` of what isn't supported of an `any`: thrown to the `catch` that takes one,
    /// else the end of the program. Ends the block.
    pub(super) fn refuse_any(&mut self, text: &str) {
        let thrown = self
            .refusing_an_any(|lw| lw.type_error_routed().is_some() && lw.throw_type_error(text));
        if !thrown {
            self.panic_msg(&format!("TypeError: {text}"));
            self.terminate(Terminator::Unreachable);
        }
    }

    /// Lowers `f`, which throws what an `any` refuses, so that the error of std's own code
    /// (`Reflect.set`, a `delete`) goes to its caller too, in a program with one error type for all.
    pub(super) fn refusing_an_any<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let routes = self.cast_routes;
        self.cast_routes |= self.cx.hir.types().one_error.is_some();
        let out = f(self);
        self.cast_routes = routes;
        out
    }

    /// `k in v` of a `v` that is no object, in code whose error a `catch` takes: Node's `TypeError`,
    /// by std's `inTypeError`. In other code the `has` slot stops the program.
    pub(super) fn throw_in_primitive(&mut self, (data, desc): (&Operand, &Operand), key: &Operand) {
        self.refusing_an_any(|lw| {
            let hook = velt_common::std_hook!(in_type_error);
            let Some((_, te)) = lw.type_error_routed() else {
                return;
            };
            let Some(h) = lw.cx.std_hook_live(hook) else {
                return;
            };
            let tag = lw.any_tag_of(desc.clone());
            let function = super::cint(TAG_FUNCTION as i128, Ty::U64);
            let none = Rvalue::Binary(BinOp::Lt, tag, function);
            let none = lw.rvalue_temp(Ty::Bool, none);
            let (bad, ok) = (lw.new_block(), lw.new_block());
            lw.branch(none, bad, ok);
            lw.switch_to(bad);
            let any = lw.cx.any_ty();
            let avt = lw.cx.ty(any);
            let v = Place::local(lw.temp(avt));
            lw.assign(proj(&v, Proj::Field(0)), Rvalue::Use(data.clone()));
            lw.assign(proj(&v, Proj::Field(1)), Rvalue::Use(desc.clone()));
            let args = vec![key.clone(), lw.addr(v)];
            lw.call_type_error(h, args, te);
            lw.switch_to(ok);
        });
    }
}
