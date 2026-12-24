//! The conditional globals ([`super`]) a load left out, for the code the program's source
//! generators write, which the load cannot read: what of them that code uses is loaded up front for
//! a check again ([`LoadOptions::preload`](crate::LoadOptions::preload)). An ordinary global is
//! only for the program's modules to name: generated code sees what its declaring module sees.

use velt_syntax::ast;

use super::{Global, Words};

/// The conditional globals not loaded whose std module is ([`crate::Loaded::later`]).
#[derive(Clone, Default)]
pub struct LaterGlobals(Vec<Later>);

/// One of them: its canonical path and its words.
#[derive(Clone)]
struct Later {
    path: String,
    words: Vec<String>,
}

impl LaterGlobals {
    /// Those of `globals` whose std module is one of `modules`, and which are not one themselves
    /// (preloaded); `canonical` gives a global's path.
    pub(crate) fn of(
        globals: Vec<Global>,
        modules: &[velt_sema::SourceModule],
        canonical: impl Fn(&std::path::Path) -> String,
    ) -> Self {
        let loaded = |path: &str| modules.iter().any(|m| m.is_std && m.path == path);
        let later = globals.into_iter().filter_map(|g| {
            let (module, words) = g.when?;
            let path = canonical(&g.file);
            (loaded(&module) && !loaded(&path)).then_some(Later { path, words })
        });
        LaterGlobals(later.collect())
    }

    /// The paths of those whose words the code `text` says, parsed as `module`.
    pub fn said_by(&self, text: &str, module: &ast::Module) -> Vec<String> {
        if self.0.is_empty() {
            return vec![];
        }
        let said = Words::of(text);
        (self.0.iter())
            .filter(|g| super::says_any(&said, module, &g.words))
            .map(|g| g.path.clone())
            .collect()
    }
}
