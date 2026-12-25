//! What a module's names stand for (`Ctx::scopes`).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::hir::DefId;

/// A name visible at module level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Def(DefId),
    Alias(u32),
}

#[derive(Clone, Default)]
pub(crate) struct ModuleScope {
    /// Own items and imports, a namespace's members (`ns.x`) among them.
    pub items: super::ScopeItems,
    /// Names declared with `export` (lists and re-exports: `crate::collect::exports`).
    pub exports: FxHashSet<String>,
    /// `import * as ns`: namespace name → module index (its exports are bound as `ns.x`).
    pub namespaces: FxHashMap<String, usize>,
    /// A nested namespace path whose module is bound under another path of this scope (`a.b.a`
    /// → `a`'s nested path; `collect::imports::bind_members`).
    pub namespace_aliases: FxHashMap<String, String>,
    /// Names bound by `import type` (types only: using one as a value is an error).
    pub type_only: FxHashSet<String>,
    /// Of those, the names their module exports only as types (`export type { x }`).
    pub via_export_type: FxHashSet<String>,
    /// `std/...` module: may import `velt/lang` (the intrinsics among it) and use std types' private members.
    pub is_std: bool,
    /// A library to the program: std or a package it depends on (`SourceModule::is_dependency`).
    pub is_library: bool,
    /// Some name has a type key (`crate::type_meanings`).
    pub type_keys: bool,
}
