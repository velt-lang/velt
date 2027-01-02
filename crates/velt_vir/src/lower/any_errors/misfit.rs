//! The text of a value from `any` that is none of the type it is converted to.

use super::*;

impl FnLower<'_, '_> {
    /// What the `TypeError` of a value with tag `k` says, which is no `ty` (named `want`).
    pub(super) fn misfit_text(&mut self, k: usize, ty: TyId, want: &str) -> String {
        let (words, an) = (self.any_context_words(), article_of(want));
        let mut msg = format!("{words}the value is not {an} {want} (it is {})", FOUND[k]);
        if let (true, Some(e)) = (k == TAG_FUNCTION as usize, self.fn_errors_name(ty)) {
            // The two may differ in what they throw alone, which neither name says.
            msg = format!("{words}the value is not {an} {want} throws {e} (it is a function of other parameter or result types, or one that throws something else)");
        }
        if k == TAG_OBJECT as usize && self.prelude_record(ty).is_some() {
            // Node reads any object as a record; Velt's objects of a fixed shape are not one.
            msg.push_str(": only a Record converts to a Record (an object of a fixed shape does not yet, #1219)");
        }
        if k == TAG_OBJECT as usize && self.methods_iface(ty) {
            // Node asks no class for it; an object literal needs no declaration here either.
            msg.push_str(&format!(": for an object of a class, the class must declare `implements {want}` (#4850); an object literal must have its members, of the same types"));
        }
        if self.field_write && self.of_literals(ty) {
            // A field an object literal gave one value for good (`{ st: "off" }` as a member of a
            // union): it has no room for another.
            msg.push_str(". The object was made with a field for that alone: give it a type whose field takes both, or make a new object");
        }
        msg
    }

    /// Is `ty` an interface with methods, which an object is only by an implementation?
    fn methods_iface(&self, ty: TyId) -> bool {
        let TyKind::Dyn(i, _) = self.cx.kind(ty) else {
            return false;
        };
        let methods = matches!(self.cx.hir.def(i), Def::Interface(x) if !x.methods.is_empty());
        methods && !self.cx.is_dynamic(ty)
    }
}
