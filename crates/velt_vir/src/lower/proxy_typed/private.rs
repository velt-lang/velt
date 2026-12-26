//! The fields of a class no trap of a proxy answers for: private ones (`#x`), and those of the classes
//! of std that hold what JavaScript keeps in internal slots (`Map`, `Set`, `WeakMap`, `WeakSet`). A
//! proxy has neither, so a read or a write through one is Node's `TypeError`.
//!
//! Each method of those classes of std tests its receiver once, before its body
//! ([`FnLower::refuse_proxied_slots`]): Node's message names the method called. The body then knows that
//! `this` is no proxy, and reads its fields as in a program without proxies. std's own code asks no trap
//! for such a method either ([`FnLower::slots_call`]): Node's built-ins run on the slots.

use velt_common::std_modules::CANONICAL_PREFIX;
use velt_sema::hir::{self, DefId, FnDef, TyId, TyKind};

use super::super::{Cx, FnLower};
use crate::vir::{Place, Terminator};

/// Does the class `a` keep what it holds in internal slots in JavaScript? No program names its fields: a
/// trap would be asked for `seqOff`.
pub(in crate::lower) fn own_slots(a: &hir::AdtDef) -> bool {
    const SLOTS: [&str; 4] = [
        velt_common::std_item!(prelude_map, "Map"),
        velt_common::std_item!(collections_set, "Set"),
        velt_common::std_item!(prelude_weak, "WeakMap"),
        velt_common::std_item!(prelude_weak_set, "WeakSet"),
    ];
    SLOTS.contains(&a.name.as_str())
}

impl Cx<'_> {
    /// Is field `index` of the class `ty` a private one (`#x`), or one of a class of std with internal
    /// slots ([`own_slots`])? No trap answers for it.
    pub(in crate::lower) fn private_field(&self, ty: TyId, index: u32) -> bool {
        match self.raw_kind(self.ph_rep(ty)) {
            TyKind::Adt(d, _) => match self.hir.def(*d) {
                hir::Def::Adt(a) => (a.fields.get(index as usize))
                    .is_some_and(|f| !f.weak && (f.name.starts_with('#') || own_slots(a))),
                _ => false,
            },
            _ => false,
        }
    }

    /// The class with internal slots that `ty` is, by its name in JavaScript.
    fn slots_class(&self, ty: TyId) -> Option<&str> {
        let TyKind::Adt(d, _) = self.raw_kind(self.ph_rep(ty)) else {
            return None;
        };
        match self.hir.def(*d) {
            hir::Def::Adt(a) if own_slots(a) => a.name.rsplit("::").next(),
            _ => None,
        }
    }

    /// The class with internal slots that `d` is a method of.
    fn slots_method(&self, d: DefId) -> Option<&str> {
        match self.hir.def(d) {
            hir::Def::Fn(f) => self.slots_class(f.self_ty?),
            _ => None,
        }
    }
}

/// What Node calls the method `name` of `class` in the message of a wrong receiver. A name of std's own
/// (`[MAP_CURSOR]`, a loop's) is one of the walks JavaScript makes with the class's iterator method.
fn slots_method_name(class: &str, name: &str) -> String {
    let name = match (class, name) {
        (_, "size") => return format!("get {class}.prototype.size"),
        ("Set", "keys") => "values",
        ("Set", n) if n.contains("Symbol") => "values",
        (_, n) if n.contains("Symbol") => "entries",
        (_, n) => n,
    };
    format!("{class}.prototype.{name}")
}

impl FnLower<'_, '_> {
    /// [`Self::proxy_guard`] of field `index` of the proxiable `ty`: Node's error for a private one.
    pub(in crate::lower) fn proxy_field_guard(&mut self, base: &Place, ty: TyId, index: u32) {
        if !self.cx.private_field(ty, index) {
            return self.proxy_guard(base);
        }
        if let Some(class) = self.cx.slots_class(ty).map(str::to_string) {
            // In a function that walks a collection it was given (a copy, a spread).
            return match self.is_checked_receiver(base) {
                true => {}
                false => self.refuse_proxied(base, &class, "Symbol.iterator"),
            };
        }
        let (name, _) = self.proxy_field(ty, index);
        self.proxy_refused(base, |lw| lw.proxy_private(&name));
    }

    /// Stop with Node's error for a private name read through a proxy.
    pub(in crate::lower) fn proxy_private(&mut self, name: &str) {
        self.panic_msg(&format!(
            "TypeError: Cannot read private member {name} from an object whose class did not declare it"
        ));
        self.terminate(Terminator::Unreachable);
    }

    /// Is this a call by std of the method `def` of a class with internal slots? No trap is asked for the
    /// method, and the method itself stops on a proxy.
    pub(in crate::lower) fn slots_call(&self, def: DefId) -> bool {
        let std = |d: DefId| self.cx.fn_def(d).name.starts_with(CANONICAL_PREFIX);
        self.cx.cur_def.is_some_and(std) && self.cx.slots_method(def).is_some()
    }

    /// At the start of `f`, a method of a class with internal slots: a proxy as its receiver ends the
    /// program with Node's message.
    pub(in crate::lower) fn refuse_proxied_slots(&mut self, f: &FnDef) {
        // (A constructor's object is new.)
        let Some(this) = self.slots_receiver(f).filter(|_| self.ctor_self.is_none()) else {
            return;
        };
        let class = f.self_ty.and_then(|t| self.cx.slots_class(t));
        let class = class.unwrap_or_default().to_string();
        let name = f.name.rsplit("::").next().unwrap_or(&f.name);
        let name = name.split_once('.').map_or(name, |(_, n)| n).to_string();
        self.refuse_proxied(&this, &class, &name);
    }

    /// Where `at` holds a proxy, Node's error for the method `name` of `class` called on it.
    fn refuse_proxied(&mut self, at: &Place, class: &str, name: &str) {
        let method = slots_method_name(class, name);
        self.proxy_refused(at, |lw| {
            lw.panic_msg(&format!(
                "TypeError: Method {method} called on incompatible receiver #<{class}>"
            ));
            lw.terminate(Terminator::Unreachable);
        });
    }

    /// The receiver of `f`, where it is a method of a class with internal slots whose type may hold a
    /// proxy.
    fn slots_receiver(&mut self, f: &FnDef) -> Option<Place> {
        self.cx.slots_class(f.self_ty?)?;
        if self.asyncx.is_some() || !f.captures.is_empty() {
            return None;
        }
        let this = f.params.first()?;
        let ty = self.sub(this.ty);
        if ty != self.sub(f.self_ty?) || !self.cx.proxiable(ty) {
            return None;
        }
        self.info.get(this.local.0 as usize)?.vir?;
        Some(self.local_place(this.local))
    }

    /// Is `at` the receiver [`Self::refuse_proxied_slots`] tested, or the new object of a constructor?
    fn is_checked_receiver(&mut self, at: &Place) -> bool {
        // (Glue built meanwhile has no variables.)
        let Some(d) = self.cx.cur_def.filter(|_| !self.info.is_empty()) else {
            return false;
        };
        let hir_prog = self.cx.hir;
        match hir_prog.def(d) {
            hir::Def::Fn(f) => self.slots_receiver(f).is_some_and(|this| this == *at),
            _ => false,
        }
    }
}
