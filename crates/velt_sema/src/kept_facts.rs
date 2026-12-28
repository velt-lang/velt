//! What a kept check (`crate::kept`) says of the program it checked.

use crate::KeptCheck;

impl KeptCheck {
    /// The modules the context checked, their paths in order (generated ones included).
    pub fn module_paths(&self) -> Vec<&str> {
        self.cx().modules.iter().map(|m| m.path.as_str()).collect()
    }

    /// The source file of each module, and whether it is std's, in the order of
    /// [`module_paths`](Self::module_paths).
    pub fn module_files(&self) -> Vec<(velt_common::FileId, bool)> {
        self.cx()
            .modules
            .iter()
            .map(|m| (m.file, m.is_std))
            .collect()
    }

    /// The number of the context's definitions.
    pub fn definitions(&self) -> usize {
        self.cx().defs.len()
    }

    /// The number of top-level items of each module, read through the context's borrows.
    pub fn items(&self) -> usize {
        self.cx().modules.iter().map(|m| m.ast.items.len()).sum()
    }

    /// The names of the program's own functions with a recorded body (the root module and the
    /// other modules that aren't std's or a package's), in definition order.
    pub fn own_functions(&self) -> Vec<String> {
        let cx = self.cx();
        let records = cx.body_records.as_ref();
        (0..cx.defs.len())
            .map(|i| crate::hir::DefId(i as u32))
            .filter(|d| records.is_some_and(|r| r.get(d).is_some()))
            .filter(|d| cx.try_fn(*d).is_some())
            .filter(|d| {
                let m = cx.fn_info(*d).module;
                !cx.modules[m].is_std && !cx.modules[m].is_dependency()
            })
            .map(|d| cx.fn_info(d).name.clone())
            .collect()
    }
}
