//! Does the `any` a function throws come from its calls through `any` alone (`any_calls`)? The
//! errors a function throws beside such a call are one `any` with the call's, so its error type
//! doesn't tell: the sources do. Asked of one check's types: an error a later check finds is in the
//! source's type there, and asked about again.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::infer::src_final;
use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{DefId, TyId};

