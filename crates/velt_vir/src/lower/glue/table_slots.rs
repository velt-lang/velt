//! Where in an `any` table the slots are that `crate::asked_slots` tells of.

use super::vtable::HIDDEN;
use crate::lower::{any_receiver, weak_object};

/// The place of the slot for the collection of cycles, in bytes.
pub(crate) const SLOT_WEAK_AT: u32 = 8 * (weak_object::SLOT_WEAK + HIDDEN) as u32;

/// The bytes up to the end of the last slot.
pub(crate) const WHOLE: usize = 8 * (any_receiver::SLOT_LENGTHS + HIDDEN + 1) as usize;
