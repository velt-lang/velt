//! The rewrites of the source a check starts with, in their order: what `velt check`, a build
//! (`whole_check.rs`) and the editor (`ide`) check is the same program. The editor's check had a
//! list of its own once, without interface merging among others, and showed errors that
//! `velt check` doesn't have.

use velt_common::Diagnostic;

use crate::{
    asserted_targets, call_sigs, defined_accessors, defined_props, enum_keys, generic_arrows,
    global_this, interface_merge, module_chunks, module_destructure, namespaces, nested_closures,
    overload_adapter, overloads, own_names, param_copies, recursive_aliases, taken_names, timings,
    to_rewrite, units, SourceModule,
};

/// What each rewrite made of the modules (`None`: nothing), and what it found.
pub(crate) struct Rewritten {
    pub(crate) chunks: module_chunks::Split,
    /// The function expressions that use their own names, rewritten (`own_names`).
    pub(crate) named: Option<Vec<SourceModule>>,
    pub(crate) asserted: asserted_targets::Asserted,
    pub(crate) destructured: Option<Vec<SourceModule>>,
    pub(crate) global_ns: namespaces::GlobalNamespaces,
    pub(crate) ns_private: Vec<namespaces::Private>,
    pub(crate) flat: Option<Vec<SourceModule>>,
    pub(crate) merged: Option<Vec<SourceModule>>,
    pub(crate) callable: Option<Vec<SourceModule>>,
    pub(crate) lifted: Option<generic_arrows::Lifted>,
    pub(crate) overloaded: Option<overloads::Rewritten>,
    pub(crate) aliased: Option<Vec<SourceModule>>,
    pub(crate) alias_blocked: recursive_aliases::Blocked,
    pub(crate) global_props: global_this::GlobalProps,
    pub(crate) globals: Option<Vec<SourceModule>>,
    pub(crate) accessors: Option<Vec<SourceModule>>,
    pub(crate) brands: defined_props::Brands,
    pub(crate) branded: Option<Vec<SourceModule>>,
    pub(crate) inits: Option<Vec<SourceModule>>,
    pub(crate) copied: Option<param_copies::Copied>,
    pub(crate) closures: Option<nested_closures::Rewritten>,
    pub(crate) taken: taken_names::TakenNames,
    /// What the rewrites report, without the closures' ([`Self::note_diags`]).
    pub(crate) diags: Vec<Diagnostic>,
}

/// The rewrites of `modules`, the program's root among them at `root`. `std_facts`: what they read
/// of std where its modules are stubs.
pub(crate) fn of(
    modules: &[SourceModule],
    root: usize,
    std_facts: Option<&units::std_facts::StdFacts>,
) -> Rewritten {
    let looks = to_rewrite::Looks::default();
    let chunks = timings::pass("rewrite: module_chunks", || {
        module_chunks::split(modules, root)
    });
    let modules = chunks.modules.as_deref().unwrap_or(modules);
    let named = timings::pass("rewrite: own_names", || own_names::rewrite(modules, &looks));
    let modules = named.as_deref().unwrap_or(modules);
    let asserted = timings::pass("rewrite: asserted_targets", || {
        asserted_targets::rewrite(modules, &looks)
    });
    let modules = asserted.modules.as_deref().unwrap_or(modules);
    let mut diags = chunks.diags.clone();
    diags.extend(timings::pass("rewrite: call_sigs::check", || {
        call_sigs::check(modules, &looks)
    }));
    let destructured = timings::pass("rewrite: module_destructure", || {
        module_destructure::rewrite(modules)
    });
    let modules = destructured.as_deref().unwrap_or(modules);
    let global_ns = timings::pass("rewrite: global_namespaces", || {
        namespaces::global_namespaces(modules)
    });
    let (flat, ns_private, found) = timings::pass("rewrite: namespaces::flatten", || {
        namespaces::flatten(modules)
    });
    diags.extend(found);
    let modules = flat.as_deref().unwrap_or(modules);
    let (merged, found) = timings::pass("rewrite: interface_merge", || {
        interface_merge::rewrite(modules)
    });
    diags.extend(found);
    let modules = merged.as_deref().unwrap_or(modules);
    let (callable, found) = timings::pass("rewrite: call_sigs", || {
        call_sigs::rewrite(modules, std_facts.map(|f| &f.fn_names))
    });
    diags.extend(found);
    let modules = callable.as_deref().unwrap_or(modules);
    let lifted = timings::pass("rewrite: generic_arrows", || {
        generic_arrows::lift(modules, &looks)
    });
    let modules = lifted.as_ref().map_or(modules, |l| &l.modules[..]);
    let overloaded = timings::pass("rewrite: overloads", || overloads::rewrite(modules));
    let modules = overloaded.as_ref().map_or(modules, |o| &o.modules[..]);
    let (aliased, alias_blocked) = timings::pass("rewrite: recursive_aliases", || {
        recursive_aliases::rewrite(modules)
    });
    let modules = aliased.as_deref().unwrap_or(modules);
    let (global_props, found, globals) = timings::pass("rewrite: global_this", || {
        global_this::rewrite(modules, &looks)
    });
    diags.extend(found);
    let modules = globals.as_deref().unwrap_or(modules);
    let (found, accessors) = timings::pass("rewrite: defined_accessors", || {
        defined_accessors::rewrite(modules, &looks)
    });
    diags.extend(found);
    let modules = accessors.as_deref().unwrap_or(modules);
    let (brands, branded) = timings::pass("rewrite: defined_props", || {
        defined_props::rewrite(modules, &looks)
    });
    let modules = branded.as_deref().unwrap_or(modules);
    let inits = timings::pass("rewrite: init_this", || enum_keys::rewrite(modules, &looks));
    let modules = inits.as_deref().unwrap_or(modules);
    let copied = timings::pass("rewrite: param_copies", || {
        param_copies::rewrite(modules, &looks)
    });
    let modules = copied.as_ref().map_or(modules, |c| &c.modules[..]);
    let closures = timings::pass("rewrite: nested_closures", || {
        nested_closures::rewrite(modules, &looks)
    });
    let taken = timings::pass("rewrite: taken_names", || {
        // (The closures leave no other declaration nested than there was.)
        let look = looks.of("look: taken_names", modules);
        let kept = closures.as_ref().map(|c| &c.kept);
        let modules = closures.as_ref().map_or(modules, |c| &c.modules[..]);
        let generic = lifted.as_ref().map(|l| &l.local_fns);
        taken_names::check(modules, &look, kept, generic)
    });
    diags.extend(taken.diags.iter().cloned());
    Rewritten {
        chunks,
        named,
        asserted,
        destructured,
        global_ns,
        ns_private,
        flat,
        merged,
        callable,
        lifted,
        overloaded,
        aliased,
        alias_blocked,
        global_props,
        globals,
        accessors,
        brands,
        branded,
        inits,
        copied,
        closures,
        taken,
        diags,
    }
}

impl Rewritten {
    /// The modules to check, rewritten from `input`: what the last rewrite that changed any made.
    pub(crate) fn modules<'a>(&'a self, input: &'a [SourceModule]) -> &'a [SourceModule] {
        let lists = [
            self.closures.as_ref().map(|c| &c.modules[..]),
            self.copied.as_ref().map(|c| &c.modules[..]),
            self.inits.as_deref(),
            self.branded.as_deref(),
            self.accessors.as_deref(),
            self.globals.as_deref(),
            self.aliased.as_deref(),
            self.overloaded.as_ref().map(|o| &o.modules[..]),
            self.lifted.as_ref().map(|l| &l.modules[..]),
            self.callable.as_deref(),
        ];
        (lists.into_iter().flatten().next()).unwrap_or_else(|| self.call_sigs_input(input))
    }

    /// The modules `call_sigs` reads std's function names from (`units::std_facts::of`).
    pub(crate) fn call_sigs_input<'a>(&'a self, input: &'a [SourceModule]) -> &'a [SourceModule] {
        (self.merged.as_deref()).unwrap_or_else(|| self.before_merge(input))
    }

    /// The modules in which an interface may still have more than one declaration.
    pub(crate) fn before_merge<'a>(&'a self, input: &'a [SourceModule]) -> &'a [SourceModule] {
        (self.flat.as_deref())
            .or(self.destructured.as_deref())
            .or(self.asserted.modules.as_deref())
            .or(self.named.as_deref())
            .or(self.chunks.modules.as_deref())
            .unwrap_or(input)
    }

    /// Tells a context what the rewrites found of the program besides its modules.
    pub(crate) fn install(
        &self,
        cx: &mut crate::ctx::Ctx,
        std_facts: Option<&units::std_facts::StdFacts>,
    ) {
        cx.ns_private = self.ns_private.clone();
        cx.global_namespaces = self.global_ns.clone();
        cx.alias_blocked = self.alias_blocked.clone();
        if let Some(l) = &self.lifted {
            cx.generic_arrow_fns = l.local_fns.clone();
            cx.generic_arrow_all = l.all_fns.clone();
            cx.unsafe_arrow_fns = l.unsafe_fns.clone();
        }
        overloads::note(cx, self.overloaded.as_ref(), std_facts);
        cx.objects.brands = self.brands.clone();
        cx.global_props = self.global_props.clone();
        cx.promoted_consts = self.chunks.promoted.clone();
        cx.asserted_rmw = self.asserted.rmw.clone();
        if let Some(c) = &self.closures {
            cx.kept_nested = c.kept.clone();
            cx.set_closure_groups(&c.groups);
        }
        cx.taken_names = self.taken.at.clone();
    }

    /// Reports what the rewrites found wrong.
    pub(crate) fn note_diags(&self, cx: &mut crate::ctx::Ctx) {
        cx.diags.extend(self.diags.iter().cloned());
        if let Some(c) = &self.closures {
            cx.diags.extend(c.diags.iter().cloned());
        }
    }

    /// Reports the implementations that don't fit their overloads, once the bodies are checked.
    pub(crate) fn check_overloads(&self, cx: &mut crate::ctx::Ctx) {
        if let Some(o) = &self.overloaded {
            overloads::report_misfits(&mut cx.diags, &o.found.sig_spans, &o.found.generic_sigs);
            overload_adapter::check_identity(cx, &o.found.adapted);
        }
    }
}

impl Rewritten {
    /// The module lists made, each with where it is, for a kept check (`kept::offer`).
    pub(crate) fn into_stages(self) -> Vec<crate::kept::Stage> {
        let vec = |v: Option<Vec<SourceModule>>| -> crate::kept::Stage {
            (v.as_ref().map(|m| m.as_ptr()), Box::new(v))
        };
        let (lifted, overloaded) = (self.lifted, self.overloaded);
        let (copied, closures) = (self.copied, self.closures);
        vec![
            vec(self.chunks.modules),
            vec(self.named),
            vec(self.asserted.modules),
            vec(self.destructured),
            vec(self.flat),
            vec(self.merged),
            vec(self.callable),
            (
                lifted.as_ref().map(|l| l.modules.as_ptr()),
                Box::new(lifted),
            ),
            (
                overloaded.as_ref().map(|o| o.modules.as_ptr()),
                Box::new(overloaded),
            ),
            vec(self.aliased),
            vec(self.globals),
            vec(self.accessors),
            vec(self.branded),
            vec(self.inits),
            (
                copied.as_ref().map(|c| c.modules.as_ptr()),
                Box::new(copied),
            ),
            (
                closures.as_ref().map(|c| c.modules.as_ptr()),
                Box::new(closures),
            ),
        ]
    }
}
