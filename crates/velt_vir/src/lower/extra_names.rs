//! Lists of names, for the hooks of extra keys (extra_keys.rs).

use velt_sema::hir::{TyId, TyKind};

use super::{cint, FnLower};
use crate::vir::{Place, Ty};

impl FnLower<'_, '_> {
    /// The names of the fields of the object type `ty`, in the order its objects list them: a new
    /// `string[]`, which the caller drops.
    pub(super) fn own_names(&mut self, ty: TyId) -> Place {
        let names: Vec<String> = match self.plain_adt(ty) {
            Some((d, _)) => (self.cx.adt_def(d).fields.iter())
                .map(|f| f.name.clone())
                .collect(),
            None => vec![],
        };
        let names = self.listed_names(ty, &names);
        self.name_array(&names)
    }

    /// The array of `names`, which the innermost scope drops.
    pub(super) fn name_array(&mut self, names: &[String]) -> Place {
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let v = self.with_capacity(cint(names.len() as i128, Ty::U64), sa);
        let vt = self.cx.ty(sa);
        let out = Place::local(self.copy_to_temp(v, vt));
        let arr = self.content(&out, sa);
        for n in names {
            let n = self.str_lit(n);
            self.push_value(&arr, str_, n);
        }
        out
    }
}
