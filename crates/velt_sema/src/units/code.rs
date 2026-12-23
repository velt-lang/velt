//! What std's unit keeps of the code of each of its definitions ([`Ctx::std_code`]) for the passes
//! of a check that go over the code a program has: each finds there what reading the body would
//! give, and decodes none.
//!
//! What is kept is written by the code of the pass that asks for it, run as std's stage ends.
//! With `VELT_UNITS_KEPT_CHECK=1` a check reads the bodies as well and compares: a pass that
//! starts to look at something else can't go on with what an older question kept.

use crate::any_iface_sites::Code;
use crate::body::lazy_std::Walk;
use crate::ctx::{Ctx, DefTable};
use crate::hir::DefId;
use crate::inst_sites::Sites;

#[derive(Clone, Debug, Default)]
pub(crate) struct StdCode {
    /// What the live walk finds (`lazy_std::live::kept`), where it is the same in every program.
    pub(crate) walk: Option<Walk>,
    /// The conversions to and from `any` and what the code instantiates (`any_iface_sites`).
    pub(crate) conversions: Option<Code>,
    /// What a function's body instantiates and the types it mentions (`inst_sites`).
    pub(crate) sites: Option<Sites>,
}

/// What is kept of the definitions of `cx`, std's unit as its stage ends.
pub(super) fn keep(cx: &Ctx) -> DefTable<StdCode> {
    let mut conversions = crate::any_iface_sites::codes(cx).into_iter();
    let mut sites = crate::inst_sites::sites(cx).into_iter();
    (crate::body::lazy_std::std_walks(cx).into_iter())
        .map(|walk| StdCode {
            walk,
            conversions: conversions.next().flatten(),
            sites: sites.next().flatten(),
        })
        .collect::<Vec<_>>()
        .into()
}

impl Ctx<'_> {
    /// Is `d`'s code that of std's unit, as it was when what is kept of it was found?
    pub(crate) fn is_std_code(&self, d: DefId) -> bool {
        let i = d.0 as usize;
        i < self.std_code.len() && self.defs.is_frozen(i) && self.info.is_frozen(i)
    }

    /// What std's unit keeps of `d`'s code, when that is still its code.
    pub(crate) fn kept_code(&self, d: DefId) -> Option<&StdCode> {
        (self.is_std_code(d)).then(|| &self.std_code[d.0 as usize])
    }

    /// The kind ([`super::kind`]) of definition `i`, told by the unit's summary for one of std's
    /// unit: reading its record decodes it.
    pub(crate) fn kind_of(&self, i: usize) -> u8 {
        match self.unit_sums.places.get(i) {
            Some(place) if i < self.unit_base as usize => place.0,
            _ => super::place(&self.info[i]).0,
        }
    }
}

// The encoding of a finished unit (`codec`): every field, so a new one fails to build.
super::codec::structs! {
    StdCode { walk, conversions, sites, }
}
