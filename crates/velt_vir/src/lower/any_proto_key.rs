//! `__proto__` as a key of a value held as `any` (#6516). A record may have it as an own key, which
//! is one like any other (any_record.rs). Of an object without that key it names the prototype,
//! which is no value here yet: a write that would not change it does nothing, as in JavaScript, and
//! what isn't supported is an error a `catch` may take, since such a key comes from outside.

use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use super::any::{TAG_FUNCTION, TAG_NULL, TAG_OBJECT};
use super::any_member::{ST_OK, ST_UNSUPPORTED};
use super::hook_calls::{self as hooks, ty, HookTy};
use super::FnLower;
use crate::vir::{self, FuncId, Operand, Place, Terminator, Ty, STR_AGG};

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

    /// [`Self::any_set_proto`] of the record at `data` with values of type `val`, which may have the key:
    /// goes on where it has it, and with an object, which is kept under the key.
    pub(super) fn record_set_proto(
        &mut self,
        (data, key, v): (vir::Local, vir::Local, vir::Local),
        ty: TyId,
        val: TyId,
    ) {
        let next = self.on_key(key, "__proto__");
        let any = self.cx.any_ty();
        let held = Operand::Copy(self.any_out(v));
        let (_, desc) = self.any_parts(held, any);
        let tag = self.any_tag_of(desc);
        let (ask, nothing) = (self.new_block(), self.new_block());
        self.terminate(Terminator::Switch {
            value: tag,
            cases: [TAG_NULL, TAG_FUNCTION, TAG_OBJECT]
                .map(|t| (t as i128, next))
                .to_vec(),
            default: ask,
        });
        self.switch_to(ask);
        let this = ty::Record::arg(self.any_this(data, ty));
        let k = ty::Str::arg(Operand::Copy(Place::local(key)));
        let keeps = hooks::record_keeps_prototype(self, [val], this, k)
            .emit(self)
            .op();
        self.branch(keeps, nothing, next);
        self.switch_to(nothing);
        self.any_set_refuse(v, ST_OK);
        self.switch_to(next);
    }

    /// What isn't supported of the member `key` is a `TypeError` for the `catch` of this function that
    /// takes one when the key is `__proto__`: it comes from outside (`o[k]` for the keys of a parsed
    /// text), and no program should end for it (#6516). Continues in the block for another key.
    pub(super) fn throw_proto_key(&mut self, before: &str, key: &Operand, after: &str) {
        if self.type_error_routed().is_none() {
            return;
        }
        let proto = self.str_lit("__proto__");
        let proto = self.operand_addr(proto, Ty::Agg(STR_AGG));
        let is = self.str_eq(key.clone(), proto);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let head = before.trim_start_matches("TypeError: ");
        if !self.throw_type_error_key(head, (key, None), after) {
            self.goto(no);
        }
        self.switch_to(no);
    }

    /// The write `r[k] = v` that std's method `def` makes with `argv`, by std's `recordAssign`
    /// instead, where `k` may be `__proto__` at run time and `v` a value that is no object: its code
    /// and its arguments. `None` elsewhere, and for the keys of a literal (`{ [k]: v }`), which are
    /// defined.
    pub(super) fn proto_safe_set(
        &mut self,
        def: DefId,
        modes: &[PassMode],
        args: &[hir::Expr],
        argv: &[Operand],
    ) -> Option<(FuncId, Vec<Operand>, Option<TyId>)> {
        if !self.user_body || self.dead() {
            return None;
        }
        let hir::Def::Fn(f) = self.cx.hir.def(def) else {
            return None;
        };
        let set = velt_common::std_key!(record_set);
        if f.name.rsplit_once("Record.").is_none_or(|(_, m)| m != set) {
            return None;
        }
        let [rec, key, value] = args else {
            return None;
        };
        if matches!(&key.kind, hir::ExprKind::Lit(hir::Lit::Str(k)) if k != "__proto__") {
            return None;
        }
        if let hir::ExprKind::Local(l, _) = &rec.kind {
            let l = self.info[l.0 as usize].vir;
            let name = l.and_then(|l| self.locals[l.0 as usize].name.as_deref());
            if name == Some(hir::FRESH_RECORD) {
                return None;
            }
        }
        let (kty, vty) = (self.sub(key.ty), self.sub(value.ty));
        if !matches!(self.cx.kind(kty), TyKind::Str) || !self.proto_value(vty) {
            return None;
        }
        let h = (self.cx).std_hook_if_loaded(velt_common::std_hook!(record_assign))?;
        let own: Vec<PassMode> = self.cx.fn_def(h).params.iter().map(|p| p.mode).collect();
        if own.len() != modes.len() || own[..2] != modes[..2] {
            return None;
        }
        let fid = self.cx.func_for(h, vec![vty]);
        // (Without where the caller is, which std's method takes last.)
        Some((fid, argv.get(..3)?.to_vec(), None))
    }

    /// May a value of type `t` be one that `o.__proto__ = v` ignores?
    fn proto_value(&mut self, t: TyId) -> bool {
        t == self.cx.any_ty()
            || matches!(
                self.cx.kind(t),
                TyKind::Str | TyKind::Bool | TyKind::Int(_) | TyKind::Float(_)
            )
    }
}
