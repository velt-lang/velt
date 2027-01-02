//! What a kept check (`crate::kept`) says of the program it checked.

use crate::defs::DefInfo;
use crate::KeptCheck;

impl KeptCheck {
    /// The modules the context checked, their paths in order (generated ones included).
    pub fn module_paths(&self) -> Vec<&str> {
        self.modules().iter().map(|m| m.path.as_str()).collect()
    }

    /// The source file of each module, and whether it is std's, in the order of
    /// [`module_paths`](Self::module_paths).
    pub fn module_files(&self) -> Vec<(velt_common::FileId, bool)> {
        (self.modules().iter())
            .map(|m| (m.file, m.is_std))
            .collect()
    }

    /// The number of top-level items of each module, read through the context's borrows.
    pub fn items(&self) -> usize {
        self.modules().iter().map(|m| m.ast.items.len()).sum()
    }

    /// The names of the program's own functions with a recorded body (the root module and the
    /// other modules that aren't std's or a package's), and of its module constants with one, each
    /// after `const `, in definition order.
    pub fn own_code(&self) -> Vec<String> {
        let cx = self.cx();
        let records = cx.body_records.as_ref();
        (0..cx.defs.len())
            .map(|i| crate::hir::DefId(i as u32))
            .filter(|d| records.is_some_and(|r| r.get(d).is_some()))
            .filter_map(|d| match &cx.info[d.0 as usize] {
                DefInfo::Fn(f) => Some((f.module, f.name.clone())),
                DefInfo::Global(g) => Some((g.module, format!("const {}", g.name))),
                _ => None,
            })
            .filter(|(m, _)| !cx.modules[*m].is_std && !cx.modules[*m].is_dependency())
            .map(|(_, name)| name)
            .collect()
    }
}
