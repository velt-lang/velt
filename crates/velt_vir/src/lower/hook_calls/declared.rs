//! The prebuilt hooks lowering calls without their module: sema declared their functions.

use velt_sema::hir::{self, DefId};

use crate::lower::record::Overview;
use crate::lower::Cx;

/// The prebuilt hook whose qualified name is `name` (`std/lang/hooks/module_blocks::moduleState`):
/// one map of the table's prebuilt hooks, built on the first call, not a scan of the table at
/// every string copy and drop.
pub(super) fn prebuilt_named(name: &str) -> Option<&'static velt_common::std_hooks::Hook> {
    type Named = rustc_hash::FxHashMap<&'static str, &'static velt_common::std_hooks::Hook>;
    static NAMED: std::sync::OnceLock<Named> = std::sync::OnceLock::new();
    let named = NAMED.get_or_init(|| {
        let mut named = Named::default();
        for h in velt_common::std_hooks::HOOKS.iter().filter(|h| h.prebuilt) {
            named.entry(h.qualified()).or_insert(h);
        }
        named
    });
    named.get(name).copied()
}

impl Cx<'_> {
    /// The function sema declared for prebuilt hook `hook` in place of loading its module
    /// (`velt_sema` `lazy_std/hook_stubs.rs` `declared_lowered`), if it did.
    pub(in crate::lower) fn hook_declared(
        &self,
        hook: &velt_common::std_hooks::Hook,
    ) -> Option<DefId> {
        crate::lower::record::answer("hook", hook.name, |o| self.find_hook_declared(hook, o))
    }

    fn find_hook_declared(
        &self,
        hook: &velt_common::std_hooks::Hook,
        o: Overview<'_>,
    ) -> Option<DefId> {
        let hir = self.hir;
        let externs = self.hook_externs.get_or_init(|| {
velt_common::mark("  ..");
            let mut externs = rustc_hash::FxHashMap::default();
            for (i, d) in hir.all_defs(o).iter().enumerate() {
                if let hir::Def::ExternFn(x) = d {
                    externs.entry(x.symbol.as_str()).or_insert(DefId(i as u32));
                    externs.entry(x.name.as_str()).or_insert(DefId(i as u32));
                }
            }
velt_common::mark("  index hook_externs");
            externs
        });
        externs
            .get(velt_common::std_hooks::prebuilt::symbol(hook).as_str())
            .copied()
    }

    /// Can lowering call hook `name` (`std_hook!`): sema checked its function, or declared it as
    /// its prebuilt object's entry point ([`Cx::hook_declared`]: the executor on WebAssembly,
    /// whose modules are then not loaded)? A choice between a hook and the runtime's own entry
    /// asks this, never only whether the function was checked: a program linking the object would
    /// call the runtime's.
    pub(in crate::lower) fn std_hook_callable(&self, name: &str) -> bool {
        self.std_hook_live(name).is_some()
            || prebuilt_named(name).is_some_and(|h| self.hook_declared(h).is_some())
    }
}
