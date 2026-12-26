//! What lowering knows of a local at its start.

use velt_sema::hir::TyId;

use super::{LInfo, LState};

impl LInfo {
    pub(super) fn new(
        vir: Option<crate::vir::Local>,
        ty: TyId,
        indirect: bool,
        droppable: bool,
        state: LState,
    ) -> Self {
        LInfo {
            vir,
            ty,
            indirect,
            droppable,
            flag: None,
            state,
            moved_fields: vec![],
            zero_parts: false,
            assigned: false,
            cell: false,
            in_cell: false,
            gen: None,
            gen_object: None,
            fixed: false,
            weak: None,
            cursor: None,
            fate: super::flags::GOES | super::flags::NAMED,
            held: false,
            some: None,
            raw: None,
        }
    }
}
