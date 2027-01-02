//! What [`crate::load_program`] is asked to load and how ([`LoadOptions`]), and whether std's
//! function bodies are kept encoded until the check reaches them ([`lazy_std_bodies`]).

use std::collections::HashMap;
use std::path::PathBuf;

use crate::{EditRoom, PackageResolver, ParsedFiles, StdAstCache};

/// Inputs of [`crate::load_program`] besides the root path.
#[derive(Default)]
pub struct LoadOptions<'a> {
    /// Further files loaded as if the root imported them (`velt check` in a package loads every
    /// module under `src/` and `tests/`), so modules they share with the root and with each
    /// other are loaded once. Their canonical paths are relative to the root's directory, like
    /// the root's own relative imports. A module loaded for an extra root whose module path is
    /// taken or reserved gets a fallback path no import can name
    /// ([`crate::Loader::fallback_name`]): those paths differ from the ones `velt build` and `velt
    /// test` give the module, so a clash here is not one there. An unreadable extra root is a
    /// diagnostic located in that file.
    pub extra_roots: &'a [PathBuf],
    /// The build cache std's parsed modules are kept in across builds ([`crate::std_ast`]; `None`:
    /// every std file is parsed).
    pub std_ast_cache: Option<StdAstCache<'a>>,
    /// Standard library root (`None` → `std/` imports fail and no prelude is loaded).
    pub std_root: Option<PathBuf>,
    /// Package dependency lookup (`None` → every package import is "not a dependency").
    pub packages: Option<&'a dyn PackageResolver>,
    /// Source of the root module instead of reading the root file (the `velt test` harness).
    pub root_source: Option<String>,
    /// Unsaved file contents by path (the language server's open documents); consulted before
    /// the disk for every module, prelude included.
    pub overlay: Option<&'a HashMap<PathBuf, String>>,
    /// A root inside [`LoadOptions::std_root`] loads as its std module (`velt/fs`), not `main`:
    /// the language server checks a std file opened in the editor as std code.
    pub std_root_as_std: bool,
    /// The root is `velt test`'s generated harness: its imports of velt/test's internal files
    /// (the runner's hooks, velt_common `std_hooks.rs`) are the compiler's, not the user's.
    pub test_harness: bool,
    /// The build's target triple (`None`: this machine's), whose conditions `#name` imports use.
    pub target: Option<String>,
    /// `--host`'s host package's condition (`vpm::host`), added to the target's for `#name`s.
    pub host_condition: Option<String>,
    pub debug_runtime: bool, // A debug runtime is linked: std's `debug-runtime` condition holds.
    /// The build is no `--release` one: a package's `development` condition holds
    /// ([`vpm::imports::DEVELOPMENT`]).
    pub development: bool,
    /// Check that the variants of each `#name` import the program resolves export the same API
    /// ([`crate::variants`]): `velt check`, `velt test` and the language server ask for it.
    pub check_variants: bool,
    /// With [`Self::check_variants`]: leave out std's own `#name` imports, which a program can't
    /// change (`velt check --std` compares them).
    pub skip_std_variants: bool,
    /// Leave the std modules sema demands during the check (`velt_common::std_hooks::
    /// ON_DEMAND_MODULES`) to [`crate::load_more`]. Without it (a caller that gives the check no
    /// load callback, and `VELT_EAGER_STD=1`) they are loaded up front, after everything else.
    pub demand_std: bool,
    /// Without [`Self::demand_std`]: leave the executor's modules to
    /// [`crate::load_more`] still (`VELT_EAGER_STD`): a program loads some only when it calls
    /// them (#2649).
    pub demand_executor: bool,
    /// std modules (canonical paths) loaded up front, after the program's own and as those are
    /// (none is [`crate::SourceModule::extra`]): what an earlier check
    /// of the program demanded that could not be served in place ([`Self::refuse_out_of_rule`]),
    /// which the driver loads for the check it starts again.
    pub preload: &'a [String],
    /// A module [`crate::load_more`] would serve against the (a1) rule ([`crate::std_index`]) is
    /// refused (`StdBatch::refused`) instead of reported as an internal error: the driver checks
    /// the program again with it in [`Self::preload`].
    pub refuse_out_of_rule: bool,
    /// Load std files as the skeletons std's snapshot keeps of them ([`crate::std_skeleton`]): a
    /// check that has std's unit on disk. A file the snapshot lacks is parsed whole.
    pub std_skeletons: bool,
    /// Parse std's function bodies whole even where the check could decode them when it reaches
    /// them (`velt_sema::lazy_bodies`): the language server, whose features read std's bodies,
    /// and a check by units, whose std unit keeps them.
    pub full_std_bodies: bool,
    /// `velt dev`: the program's own files get room for edits ([`EditRoom`]).
    pub edit_room: Option<EditRoom>,
    /// What a load of the program that was thrown away parsed ([`ParsedFiles`]).
    pub parsed: std::cell::RefCell<ParsedFiles>,
    /// The bytes of the program's source, its packages' as [`Self::apart`] says, above which the load
    /// ends where it is ([`crate::Loaded::stopped`]): what it is for doesn't serve a program that large.
    pub stop_above: Option<usize>,
    /// The program is to be written as JavaScript (`velt build --js`): the build has the condition
    /// `browser` and no target's, what only JavaScript has is parsed too
    /// (`velt_syntax::ParseOptions::for_js`), `import("./page")` is followed, and nothing of std is
    /// loaded: a module that imports a value of std has no entry for it in its
    /// [`crate::SourceModule::imports`]. Imports that say `type` are not followed.
    pub for_js: bool,
    /// The packages whose source doesn't count as the others' for [`Self::stop_above`].
    pub apart: Option<Apart>,
}

/// Packages whose source counts for a program's size only where it is much.
#[derive(Clone, Debug, Default)]
pub struct Apart {
    pub names: std::collections::BTreeSet<String>,
    /// So many bytes of all of them together count for nothing.
    pub most: usize,
}

impl Apart {
    /// The size of a program with `own` bytes, of itself and the other packages, and `apart` of these.
    pub fn counted(&self, own: usize, apart: usize) -> usize {
        own + if apart > self.most { apart } else { 0 }
    }
}

/// Are std function bodies kept encoded until the check reaches them (`velt_sema::lazy_bodies`)?
/// Not with `VELT_LAZY_STD_BODIES=0`, which parses them as they are (to compare).
pub fn lazy_std_bodies() -> bool {
    std::env::var_os("VELT_LAZY_STD_BODIES").is_none_or(|v| v != "0")
}
