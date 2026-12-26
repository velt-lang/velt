//! Loading what sema demands during a check.

use velt_loader::{self as loader, LoadOptions};

use super::{BuildOptions, CheckScope, Session};

/// How the program is loaded, by [`load_modules`] and when sema demands more ([`StdLoad`]).
pub(super) fn load_options<'a>(
    generator_build: bool,
    opts: &'a BuildOptions,
    scope: &'a CheckScope,
) -> LoadOptions<'a> {
    LoadOptions {
        std_root: loader::std_root(),
        packages: opts
            .packages
            .as_ref()
            .map(|g| g as &dyn loader::PackageResolver),
        root_source: opts.root_source.clone(),
        test_harness: opts.test_harness,
        overlay: None,
        // A source generator host for std's generators sits in the std root and imports their
        // internal files: it is std code (docs/internals/design/source-generators.md "Running
        // generators").
        std_root_as_std: generator_build,
        target: Some(opts.target()),
        host_condition: opts.host.as_ref().map(|h| h.config.condition.clone()),
        debug_runtime: super::debug_runtime::debug_runtime(),
        check_variants: opts.check_variants,
        // A program can't change std's variants: `velt check --std` compares them.
        skip_std_variants: scope.units || !scope.eager_std,
        extra_roots: &scope.extra_roots,
        std_ast_cache: crate::build_cache::std_ast_cache(),
        // By units with std's unit on disk the modules a demand could ask for are its stubs
        // (`all_std::add_stubs`), not loaded up front.
        demand_std: (!scope.eager_std || scope.std_stubs) && loader::demand_std_on(),
        // `VELT_EAGER_STD`: all of std up front but the executor's modules, which are served on
        // demand still (`StdLoad::serve`). `velt check --std` and `VELT_CHECK_ALL_STD`, which check
        // with laziness off (no live set demands the executor), load them up front too.
        demand_executor: !scope.eager_std && std::env::var_os("VELT_CHECK_ALL_STD").is_none(),
        preload: &scope.preload,
        refuse_out_of_rule: true,
        std_skeletons: scope.std_stubs && !generator_build,
        // A check by units keeps std's declarations, bodies included, in std's unit, which a
        // later check by units checks again (its glue): they must be whole there.
        full_std_bodies: scope.units,
        edit_room: None,
    }
}

/// How sema loads what it demands during a check (`velt_sema::std_load`): [`loader::load_more`]
/// going on from the program's load.
pub(crate) struct StdLoad<'a> {
    state: &'a mut loader::LoadState,
    base: &'a [velt_sema::SourceModule],
    generator_build: bool,
    opts: &'a BuildOptions,
    scope: &'a CheckScope,
    /// The files of the modules served.
    pub(super) files: Vec<velt_common::FileId>,
    /// The modules served, which the check owns from then on ([`Served`]).
    pub(crate) served: Vec<Served>,
    /// The demanded modules that could not be served in place (velt_loader
    /// `LoadOptions::refuse_out_of_rule`): the driver checks the program again with them loaded
    /// up front (`sema_stage`).
    pub(crate) refused: Vec<String>,
    /// The prebuilt hook modules' objects the build may link instead of loading the modules
    /// (`std_cache::prebuilt`, `velt_sema::Loads::prebuilt`).
    pub(crate) prebuilt: Option<&'a super::std_cache::Finder>,
    /// What the check knows of std's functions without their bodies (`std_known`).
    pub(crate) known: Option<&'a velt_sema::std_known::StdKnown>,
    /// The std modules found to be `known`'s: the load's, and those [`StdLoad::is_same`] asked of.
    compared: std::collections::HashSet<String>,
    /// The build's recording of what it looks at (`vpm::probe`, for the stamp), which the type
    /// checker's thread, where demanded modules load, does not have: the loads record with it
    /// here, and what they noted joins the recording when this is dropped.
    carried: Option<vpm::probe::Carried>,
    seen: vpm::probe::Seen,
}

impl<'a> StdLoad<'a> {
    pub(super) fn new(
        (state, base): (&'a mut loader::LoadState, &'a [velt_sema::SourceModule]),
        generator_build: bool,
        (opts, scope): (&'a BuildOptions, &'a CheckScope),
        (prebuilt, known): (
            Option<&'a super::std_cache::Finder>,
            Option<&'a velt_sema::std_known::StdKnown>,
        ),
    ) -> Self {
        StdLoad {
            state,
            base,
            generator_build,
            opts,
            scope,
            files: vec![],
            served: vec![],
            refused: vec![],
            prebuilt,
            known,
            compared: Default::default(),
            carried: vpm::probe::carry(),
            seen: Default::default(),
        }
    }

    /// Whether the check covers modules besides those the program reaches: `velt check` of a
    /// package, which checks all of its modules and tests.
    pub(crate) fn whole_package(&self) -> bool {
        !self.scope.extra_roots.is_empty()
    }

    /// The files of the std modules in `modules` and of those `more` served
    /// ([`Session::std_files`]).
    pub(super) fn std_files(
        more: Option<Self>,
        modules: &[velt_sema::SourceModule],
    ) -> Vec<velt_common::FileId> {
        let served = more.map_or(vec![], |mut m| std::mem::take(&mut m.files));
        let std = modules.iter().filter(|m| m.is_std).map(|m| m.file);
        std.chain(served).collect()
    }

    /// Is std module `path`, which the check has not loaded, with all it imports, the one `known`
    /// was made from (`velt_sema::Loads::same`)?
    pub(crate) fn is_same(&mut self, path: &str) -> bool {
        let Some(modules) = self.known.and_then(|k| k.reached(path)) else {
            return false;
        };
        if self.compared.is_empty() {
            let std = self.base.iter().filter(|m| m.is_std);
            self.compared.extend(std.map(|m| m.path.clone()));
        }
        modules.into_iter().all(|m| {
            let had = self.compared.contains(m) || self.served.iter().any(|s| s.path == m);
            had || {
                let same =
                    (self.known).is_some_and(|k| super::std_known::is_same_file(k, self.state, m));
                same && self.compared.insert(m.to_string())
            }
        })
    }

    pub(crate) fn serve(&mut self, sess: &mut Session, demanded: &[String]) -> velt_sema::StdBatch {
        // With std up front (`VELT_EAGER_STD`), only the executor's modules, the TLS client's
        // and server's, `JSON.stringify`'s replacer function's, and a run-time format line's
        // (its formatter's and `%j`'s of an `any`) are left to demand (the TLS ones are refused,
        // so the program is checked again with them up front, as without it), the iterator
        // helpers' and the walks through `any`'s, the hook of an object literal's method read
        // as a value (velt_sema `lazy_std/literal_method.rs`), `Proxy`'s, which views of
        // objects demand, and the conversions `BigInt(x)` calls (velt_sema
        // `body/expr/bigint_call.rs`) of velt/math's `BigInt`, whose module doesn't name them,
        // and `{ ...r }`'s variant for a program that can define properties on records
        // (velt_sema `record_literal.rs`), which only the programs that load `Record`'s
        // defined properties demand, so it is no module loaded up front (`ON_DEMAND_MODULES`),
        // nor is that of a literal with an accessor whose key is known at run time (velt_sema
        // `body/expr/run_time_accessors.rs`), as it would load `Proxy` for every program;
        // anything else demanded is not served, as without a loader.
        let executor_only: Vec<String>;
        let demanded = match loader::demand_std_on() {
            true => demanded,
            false => {
                executor_only = (demanded.iter())
                    .filter(|p| {
                        loader::executor_module(p)
                            || loader::tls_module(p)
                            || loader::json_replace_module(p)
                            || velt_sema::iteration_module(p)
                            || velt_sema::object_views_module(p)
                            || p.as_str() == velt_common::std_module!(lang_this_fn_literal_method)
                            || p.as_str() == velt_common::std_module!(prelude_bigint_convert)
                            || p.as_str() == velt_common::std_module!(lang_record_spread_defined)
                            || p.as_str() == velt_common::std_module!(lang_hooks_proxy_literal)
                    })
                    .cloned()
                    .collect();
                &executor_only[..]
            }
        };
        // After a refusal this check is thrown away: what it demands next is not served (the
        // load's state holds the refused modules, which the check does not).
        if !self.refused.is_empty() {
            self.refused.extend(demanded.iter().cloned());
            return refusal(demanded);
        }
        // Whole: what may be served in place is read off the parse (velt_loader `std_index`).
        let load = LoadOptions {
            std_skeletons: false,
            ..load_options(self.generator_build, self.opts, self.scope)
        };
        let (sm, diags) = (&mut sess.sm, &mut sess.diagnostics);
        let mut load_more = || loader::load_more(sm, self.state, self.base, demanded, &load, diags);
        let batch = match &mut self.carried {
            Some(carried) => {
                let (batch, seen) = carried.record(load_more);
                self.seen.extend(seen);
                batch
            }
            None => load_more(),
        };
        // A module the table of std's functions was not made from: the program is checked again
        // with it loaded up front, and so without the table (`std_known::open`).
        let same = |m: &velt_sema::SourceModule| {
            let table = self.known.filter(|_| m.is_std);
            table.is_none_or(|t| super::std_known::is_same(t, self.state, &sess.sm, m))
        };
        let other = batch.modules.iter().find(|m| !same(m));
        if let Some(m) = other {
            super::std_known::trace(|| format!("given up: demanded another {}", m.path));
        }
        // The same for what a demanded module runs beyond what is loaded, once the check counts on it.
        let known = self.known.filter(|t| other.is_none() && t.knows_beyond());
        let beyond = known.is_none_or(|t| {
            let std = batch.modules.iter().filter(|m| m.is_std);
            super::std_known::beyond_is_same(
                t,
                self.state,
                &std.map(|m| &*m.path).collect::<Vec<_>>(),
            )
        });
        if !batch.refused.is_empty() || other.is_some() || !beyond {
            self.refused.extend(demanded.iter().cloned());
            return refusal(demanded);
        }
        self.files.extend(batch.modules.iter().map(|m| m.file));
        self.served.extend(batch.modules.iter().map(|m| Served {
            path: m.path.clone(),
            file: m.file,
            imports: m.imports.clone(),
        }));
        batch
    }
}

impl Drop for StdLoad<'_> {
    /// Dropped on the thread that started the check, which holds the recording.
    fn drop(&mut self) {
        vpm::probe::merge(std::mem::take(&mut self.seen));
    }
}

/// A std module served on demand, as the driver still knows it once the check owns it: what
/// generating for a generated function it declares needs (`crate::generate`), since the
/// program's load does not hold the module.
pub(crate) struct Served {
    pub path: String,
    pub file: velt_common::FileId,
    /// [`velt_sema::SourceModule::imports`].
    pub imports: Vec<(String, String)>,
}

/// The answer to a refused demand: it tells the check to stop (velt_sema `StdLoads::refused`).
fn refusal(demanded: &[String]) -> velt_sema::StdBatch {
    velt_sema::StdBatch {
        refused: demanded.to_vec(),
        ..Default::default()
    }
}
