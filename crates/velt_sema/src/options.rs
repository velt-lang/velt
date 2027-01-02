//! The options of a check ([`crate::check_with`]).

/// What [`crate::check_with`] requires of the program beyond being well-typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckOptions {
    /// The root module must define `main` (a program to build or run). Without it a root with no
    /// `main` is a library module: every body is still checked and the program's `entry` is
    /// `None`; a `main` that is there is validated either way.
    pub require_main: bool,
    /// Check every definition of std, also those the program never reaches (`velt check
    /// --std`); otherwise std's bodies are checked as the program reaches them (lazy std).
    pub eager_std: bool,
    /// Check by units (#2943 M1, `crate::units`): std collected and checked whole as its own
    /// unit, frozen, then the program checked against it; writes across the boundary are counted
    /// and printed. Needs every std module loaded and `eager_std`. Additive.
    pub units: bool,
    /// A key of this compiler and std's sources, which the driver gives a check by units with
    /// std as a unit of its own (`VELT_UNITS=2`): with `VELT_UNITS_DISK` set, std's unit is kept
    /// on disk under it and loaded instead of checking std (`crate::units::disk`). `None`: std
    /// is checked. Additive.
    pub std_key: Option<u64>,
    /// The target is wasm32, where C's pointers, `size_t` and `ssize_t` are 4 bytes and Velt's
    /// `Ptr<T>`, `usize` and `isize` 8: a read or write through a `Ptr` of a type holding one
    /// isn't C's memory there, and is refused (`Ctx::c_memory_refused`, #3094).
    pub wasm32: bool,
    /// The build makes the patterns' programs (velt_vir `LowerOptions::regex_images`): std's code that compiles
    /// patterns is live only where one isn't known. Additive.
    pub regex_images: bool,
    /// The build is for the `velt dev` JIT (velt_vir `LowerOptions::jit`), where code is swapped
    /// in: a `with` counts the `Mutex` it holds for std's module lock (#3467).
    pub jit: bool,
    /// `velt dev` runs the program, by the JIT or as an executable (`--exe`): std's code that takes
    /// its listeners from the supervisor is compiled (`stdUsed("veltDev")`), which
    /// no other program has. Additive.
    pub supervised: bool,
    /// With `std_key`, the std modules the program does not load are stubs: the module's path,
    /// `is_std` and file, no items and no imports (the driver loads only what the program
    /// reaches). Such a check is served by std's unit on disk and the facts kept with it
    /// (`crate::units::std_facts`) or not at all: when either is missing or refused, it stops
    /// and [`crate::take_stubs_refused`] says so, and the driver checks again with every std
    /// module. Additive.
    pub std_stubs: bool,
    /// Nothing lowers the checked program (`velt check`): by units, the std functions the
    /// program doesn't reach are left absent, not given the stubs lowering reads
    /// (`lazy_std::units_stubs`). Additive.
    pub check_only: bool,
    /// Keep what this check, of all of std, finds of its functions for other checks
    /// (`crate::std_known`, [`crate::std_known::take_made`]). Additive.
    pub make_std_known: bool,
    /// The check is of the world of std's prebuilt object: the functions that can be its entries
    /// ([`crate::entries`]) are live. Additive.
    pub entry_world: bool,
    /// For wasm32: a check that fails says its panic whole (`panicExit`), not in parts
    /// (panic_parts.velt): a prebuilt object of std's leaves through the program's.
    pub whole_panics: bool,
    /// The process ends with the build the check is for: what the check made and the program doesn't have
    /// is left to the system, as is std's unit's file, mapped. Giving both back took 7 ms of a small
    /// program's build. Additive.
    pub ends: bool,
    /// The program is built as a library, which its host starts and calls: std's entry points for
    /// that (std/lang/hooks/sched_library.velt) and the executor are in it. Additive.
    pub library: bool,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            require_main: true,
            eager_std: false,
            units: false,
            std_key: None,
            wasm32: false,
            regex_images: false,
            jit: false,
            supervised: false,
            std_stubs: false,
            check_only: false,
            make_std_known: false,
            entry_world: false,
            whole_panics: false,
            ends: false,
            library: false,
        }
    }
}
