//! The globals ([`super`]) that an edit of a running program is the first to name: the load left them out,
//! and the reload, which goes on from its check (velt_sema `KeptCheck::reload_reparsed`), loads them as it does
//! the std modules the edited code demands.

use velt_common::SourceMap;
use velt_sema::SourceModule;
use velt_syntax::ast;

use super::{Global, Words};
use crate::LoadState;

/// The globals a load left out, by their canonical paths.
#[derive(Default)]
pub(crate) struct LeftOut(Vec<(String, Global)>);

impl LeftOut {
    pub(crate) fn of(globals: &[Global], canonical: impl Fn(&std::path::Path) -> String) -> Self {
        LeftOut(
            globals
                .iter()
                .map(|g| (canonical(&g.file), g.clone()))
                .collect(),
        )
    }
}

impl LoadState {
    /// The globals the load left out that a program needs whose modules are `modules`, but for the edited ones, which
    /// are `edited` now (their texts and parses): those the edited code names; and, for what the program says
    /// anywhere, the conditional ones of the std modules that were loaded for an edit ([`crate::load_more`]).
    pub fn globals_used(
        &self,
        modules: &[SourceModule],
        edited: &[(&str, &ast::Module)],
        sm: &SourceMap,
    ) -> Vec<String> {
        let has = |all: &[SourceModule], path: &str| all.iter().any(|m| m.is_std && m.path == path);
        let more = self.modules.get(self.base..).unwrap_or_default();
        let edited: Vec<_> = (edited.iter())
            .map(|(text, module)| (Words::of(text), *module, super::bound_names(module)))
            .collect();
        let uses = |g: &Global| match &g.when {
            None => (edited.iter())
                .any(|(said, m, own)| super::names_any(&g.names, (said, m), own, &mut None)),
            Some((of, words)) => {
                let late = !has(modules, of) && has(more, of);
                let says = |m: &SourceModule| {
                    super::says_any(&Words::of(sm.get(m.file).text()), &m.ast, words)
                };
                (late || has(modules, of))
                    && ((edited.iter()).any(|(said, m, _)| super::says_any(said, m, words))
                        || late && modules.iter().filter(|m| !m.is_std).any(says))
            }
        };
        (self.left_out.0.iter())
            .filter(|(path, g)| !has(modules, path) && uses(g))
            .map(|(path, _)| path.clone())
            .collect()
    }
}
