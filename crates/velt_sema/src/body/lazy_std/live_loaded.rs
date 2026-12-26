//! The modules of std the program loads, in a check by units: those a load of std on demand gives
//! the whole-program check.

use super::super::*;

/// The modules the program's modules, the prelude's, those lowering calls into by name
/// (`crate::body::lazy_std::called_by_name`) and the `reached` ones import, transitively: what the loader
/// loads when std is loaded on demand, by module index.
pub(super) fn import_closure(cx: &mut Ctx, reached: &[bool]) -> Vec<bool> {
    let n = cx.modules.len();
    for m in cx.units_walk.starts.len()..n {
        let module = &cx.modules[m];
        let starts = !module.is_std
            || m == cx.root
            || in_prelude(module)
            || (!module.extra && crate::body::lazy_std::called_by_name(&module.path));
        cx.units_walk.starts.push(starts);
    }
    if let Some((asked, answer)) = &cx.units_walk.closure {
        if asked == reached && answer.len() == n {
            return answer.clone();
        }
    }
    let answer = import_closure_of(cx, reached);
    cx.units_walk.closure = Some((reached.to_vec(), answer.clone()));
    answer
}

/// [`import_closure`], worked out.
fn import_closure_of(cx: &Ctx, reached: &[bool]) -> Vec<bool> {
    let n = cx.modules.len();
    let mut seen = vec![false; n];
    let mut todo: Vec<usize> = (0..n)
        .filter(|&m| cx.units_walk.starts[m] || reached.get(m).copied().unwrap_or(false))
        .collect();
    // A check that loaded all of std where no unit on disk served it: the specifiers the
    // program's own load resolved, and for a std module that load didn't have, the imports std's
    // unit keeps (as a stub's are), resolved over these modules.
    let program_load = crate::units::program_load();
    let kept: Vec<Vec<usize>> = match &program_load {
        Some(_) => {
            let mut by_path: rustc_hash::FxHashMap<&str, usize> = Default::default();
            for (i, m) in cx.modules.iter().enumerate() {
                by_path.entry(m.path.as_str()).or_insert(i);
            }
            (crate::units::imports::of_modules(&cx.modules).iter())
                .map(|i| {
                    (i.iter())
                        .filter_map(|(_, p, _)| by_path.get(p.as_str()).copied())
                        .collect()
                })
                .collect()
        }
        None => vec![],
    };
    while let Some(m) = todo.pop() {
        if std::mem::replace(&mut seen[m], true) {
            continue;
        }
        let module = &cx.modules[m];
        if let (Some(load), true) = (&program_load, module.is_std) {
            let targets: Vec<usize> = match load.get(&module.path) {
                Some(specs) => (cx.import_targets.get(m).into_iter().flatten())
                    .filter(|(spec, _)| specs.iter().any(|s| s == *spec))
                    .map(|(_, &t)| t)
                    .collect(),
                None => kept.get(m).cloned().unwrap_or_default(),
            };
            todo.extend(targets.into_iter().filter(|&t| t < n && !seen[t]));
            continue;
        }
        // A module this load loaded imports what the loader resolved of it: a re-export that
        // nothing asked a name of is left out (`SourceModule::imports`). The targets std's unit
        // kept for it name every import its source has (`units::imports`), and fill in only for a
        // stub, which has none of its own: else a check with std's unit from disk loads more
        // than one that made the unit (#2943).
        let stub = module.is_std && module.ast.items.is_empty();
        let targets = (cx.import_targets.get(m).into_iter().flatten())
            .filter(|(spec, _)| stub || module.imports.iter().any(|(s, _)| s == *spec))
            .map(|(_, &t)| t);
        todo.extend(targets.filter(|&t| t < n && !seen[t]));
    }
    seen
}

/// The modules lazy std loads before the check demands more: the program's,
/// the std modules a program module imports directly, the prelude's (`std/prelude/…`), and the
/// hooks' modules it loads with the prelude whose functions lowering calls by name with nothing
/// of them in the program: the allocator's, and the methods of a value held as `any`
/// (`velt_common::std_hooks::any_methods`). In a check that expects views, also the global
/// module of `Proxy`, which a whole-program check demands then (`object_view_demand::
/// demand_proxy`): its slot makes the class live, and with it the view maker `[PROXY_VIEW]` and
/// the traps lowering calls by name (`[PROXY_GET]`, …); without it a build by units lowered a
/// cast that makes a view with no view maker and was refused.
pub(crate) fn units_loaded_modules(cx: &Ctx) -> Vec<bool> {
    let mut loaded = program_loaded_modules(cx);
    let proxy = crate::object_view_demand::proxy_demanded(cx);
    // Where a write through a view is tested, also the hook that asks an array's elements.
    let tested = proxy && !cx.object_impls.views.tests.is_empty();
    let proxy = proxy.then_some(crate::object_view_demand::PROXY_GLOBAL);
    let tested = tested.then_some(velt_common::std_module!(lang_hooks_any_record));
    for path in [
        velt_common::std_module!(lang_hooks_heap),
        velt_common::std_module!(lang_hooks_any_methods),
        velt_common::std_module!(lang_hooks_any_array_methods),
        velt_common::std_module!(lang_hooks_any_string_patterns),
    ]
    .into_iter()
    .chain(proxy)
    .chain(tested)
    {
        if let Some(m) = crate::collect::exports::std_module(cx, path) {
            loaded[m] = true;
        }
    }
    loaded
}

/// The modules lazy std loads for the program before its bodies are checked: those it starts from
/// ([`units_loaded_modules`]) and what they import.
pub(crate) fn first_loaded(cx: &mut Ctx) -> Vec<bool> {
    let loaded = units_loaded_modules(cx);
    import_closure(cx, &loaded)
}

/// Is `module` one of the prelude's (`std/prelude/…`) that the program loads: not a global loaded
/// on demand that it doesn't name?
fn in_prelude(module: &crate::SourceModule) -> bool {
    module.path.starts_with("std/prelude/") && !module.extra
}

/// [`units_loaded_modules`]' modules of the program, its direct imports and the prelude.
fn program_loaded_modules(cx: &Ctx) -> Vec<bool> {
    let mut loaded = vec![false; cx.modules.len()];
    for m in 0..cx.modules.len() {
        let module = &cx.modules[m];
        if module.is_std && m != cx.root {
            loaded[m] |= in_prelude(module);
            continue;
        }
        loaded[m] = true;
        for &t in cx
            .import_targets
            .get(m)
            .into_iter()
            .flat_map(|t| t.values())
        {
            if t < loaded.len() {
                loaded[t] = true;
            }
        }
    }
    loaded
}

/// [`walk_units_program`] loaded the `new` modules: the methods there of the live classes and
/// structs that are live with them ([`super::super::class_methods`]) are live now, and the
/// implementations there are considered again.
pub(super) fn units_loaded_more(cx: &mut Ctx, loaded: &[bool], new: &[bool]) {
    cx.lazy.live.units_loaded = loaded.to_vec();
    cx.lazy.live.opened = None;
    let adts: Vec<DefId> = cx.lazy.live.adts.iter().copied().collect();
    let mut found = vec![];
    for d in adts {
        let ms = super::super::class_methods::with_class(cx, d);
        found.extend(ms.into_iter().filter(|&m| {
            let new = |module: usize| new.get(module).copied().unwrap_or(false);
            // As where the walk meets the class (`super::super::live_types_of`): which modules are
            // new depends on the way it took.
            fn_module(cx, m).is_some_and(new) && !crate::std_known::unseen(cx, m)
        }));
    }
    for m in found {
        mark(cx, m);
    }
    let late = super::note_std_subclasses(cx, new);
    super::super::live_types_of(cx, vec![], late);
}
