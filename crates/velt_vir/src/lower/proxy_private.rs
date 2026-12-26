//! The fields of a class no trap of a proxy answers for: private ones (`#x`), and those of the classes
//! of std that hold what JavaScript keeps in internal slots. A proxy has neither: a read or write
//! through one (proxy_typed.rs) is Node's `TypeError`.

use velt_common::std_modules::CANONICAL_PREFIX;
use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::{Cx, FnLower};
use crate::vir::{Operand, Place, Terminator, Ty};

/// Does the class `a` keep what it holds in internal slots in JavaScript (`Map`, `Set`)? A proxy of one
/// has none of them, and no program names their fields: a trap would be asked for `seqOff`.
pub(super) fn own_slots(a: &hir::AdtDef) -> bool {
    const SLOTS: [&str; 2] = [
        velt_common::std_item!(prelude_map, "Map"),
        velt_common::std_item!(collections_set, "Set"),
    ];
    SLOTS.contains(&a.name.as_str())
}

impl Cx<'_> {
    /// Is field `index` of the class `ty` a private one (`#x`), or one of a class of std with internal
    /// slots ([`own_slots`])? No trap answers for it: a proxy has no such field, and a read or write
    /// through one is Node's `TypeError`.
    pub(super) fn private_field(&self, ty: TyId, index: u32) -> bool {
        match self.raw_kind(self.ph_rep(ty)) {
            TyKind::Adt(d, _) => match self.hir.def(*d) {
                hir::Def::Adt(a) => (a.fields.get(index as usize))
                    .is_some_and(|f| !f.weak && (f.name.starts_with('#') || own_slots(a))),
                _ => false,
            },
            _ => false,
        }
    }

    /// Is `d` a method of a class with internal slots?
    fn is_slots_method(&self, d: DefId) -> bool {
        (self.fn_def(d).self_ty).is_some_and(|t| match self.raw_kind(t) {
            TyKind::Adt(c, _) => own_slots(self.adt_def(*c)),
            _ => false,
        })
    }

    /// What Node calls the method `d` of `Map` or `Set` in the message of a wrong receiver.
    fn slots_method_name(&self, d: DefId) -> String {
        let name = self.fn_def(d).name.rsplit("::").next().unwrap_or("");
        let (class, name) = name.split_once('.').unwrap_or(("Map", name));
        let name = match (class, name) {
            ("Set", "keys") => "values",
            (_, "size") => return format!("get {class}.prototype.size"),
            (_, n) if n.contains("Symbol.iterator") && class == "Set" => "values",
            (_, n) if n.contains("Symbol.iterator") => "entries",
            (_, n) => n,
        };
        format!("{class}.prototype.{name}")
    }
}

impl FnLower<'_, '_> {
    /// [`Self::proxy_guard`] of field `index` of the proxiable `ty`: Node's error for a private one.
    pub(super) fn proxy_field_guard(&mut self, base: &Place, ty: TyId, index: u32) {
        if !self.cx.private_field(ty, index) {
            return self.proxy_guard(base);
        }
        let (name, _) = self.proxy_field(ty, index);
        self.proxy_refused(base, |lw| match name.starts_with('#') {
            true => lw.proxy_private(&name),
            false => lw.proxy_receiver_refused(ty),
        });
    }

    /// Stop with Node's error for a private name read through a proxy.
    pub(super) fn proxy_private(&mut self, name: &str) {
        self.panic_msg(&format!(
            "TypeError: Cannot read private member {name} from an object whose class did not declare it"
        ));
        self.terminate(Terminator::Unreachable);
    }

    /// Is `def` a method of a class with internal slots that std calls here? Where the receiver `recv`
    /// is a proxy the program ends: Node's own code asks no trap for a method.
    pub(super) fn own_slots_method(&mut self, def: DefId, recv: &Operand) -> bool {
        let std = |lw: &Self, d: DefId| lw.cx.fn_def(d).name.starts_with(CANONICAL_PREFIX);
        if !self.cx.is_slots_method(def) || !self.cx.cur_def.is_some_and(|d| std(self, d)) {
            return false;
        }
        let Some(ty) = self.cx.fn_def(def).self_ty else {
            return false;
        };
        let at = self.copy_to_temp(recv.clone(), Ty::Ptr);
        self.proxy_refused(&Place::local(at), |lw| lw.proxy_receiver_refused(ty));
        true
    }

    /// Stop with Node's error for a method of the class `ty`, one with internal slots, that runs on a
    /// proxy: the method is the function lowered here, or one that called it.
    fn proxy_receiver_refused(&mut self, ty: TyId) {
        let of = match (self.cx.cur_def).filter(|&d| self.cx.is_slots_method(d)) {
            Some(d) => format!("Method {}", self.cx.slots_method_name(d)),
            None => "a method".into(),
        };
        let class = match self.cx.kind(ty) {
            TyKind::Adt(d, _) => self.cx.adt_def(d).name.clone(),
            _ => super::ice("a private field of no class"),
        };
        let class = class.rsplit("::").next().unwrap_or(&class);
        self.panic_msg(&format!(
            "TypeError: {of} called on incompatible receiver #<{class}>"
        ));
        self.terminate(Terminator::Unreachable);
    }
}
