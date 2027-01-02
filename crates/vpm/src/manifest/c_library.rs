//! `native.c.<library>` of package.velt (docs/internals/design/c-ffi.md): where a C library
//! comes from per target, and the headers its declarations are checked against.

use super::Manifest;

/// A C library of a package (`native.c.<library>`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CLibraryConfig {
    /// `system`: the platform's library by build condition, in the order written
    /// (`"sqlite3"`, `"framework:Accelerate"`).
    pub system: Vec<(String, String)>,
    /// `headers`: the C headers the library's declarations are checked against, as written: a
    /// path relative to the package root (`native/sqlite3.h`), or `<string.h>` for a header of
    /// the C library's.
    pub headers: Vec<String>,
    /// `unchecked: true`: the library has no headers (a binary-only SDK), so its declarations
    /// go unchecked, which `velt check` and `allowNative`'s error say.
    pub unchecked: bool,
    /// `sources`: the C files of a library the package ships, relative to the package root, each
    /// under `native/`. `velt native build` compiles them with the pinned zig.
    pub sources: Vec<String>,
    /// `defines`: the preprocessor definitions its sources and headers are compiled with.
    pub defines: Vec<(String, String)>,
    /// `crate`: the directory under `native/` of a Rust crate (its `Cargo.toml` and
    /// `Cargo.lock`) whose `extern "C"` functions the library is. `velt native build` builds it
    /// with cargo.
    pub crate_dir: Option<String>,
    /// `includes`: directories under `native/`, relative to the package root, that its sources
    /// and headers find `#include <...>` files in (`native/glfw/include`), searched in order
    /// after the package root.
    pub includes: Vec<String>,
    /// `platforms`: what a `sources` library adds on the targets with a build condition, by
    /// condition in the order written ([`CLibraryConfig::for_target`]).
    pub platforms: Vec<(String, CPlatformConfig)>,
    /// `threads`: the most threads the library's pool runs its async calls on (`declare c async`),
    /// from 1 to [`MAX_POOL_THREADS`]; unset, the cores. The root's `nativeThreads` and
    /// `VELT_NATIVE_THREADS_<LIB>` override it.
    pub threads: Option<u32>,
}

/// The most threads a library's pool may be given (std/ffi/native_pool.velt's `MAX_THREADS`).
pub const MAX_POOL_THREADS: u32 = 4096;

/// `platforms.<condition>` of a C library built from `sources`: what a target with that condition
/// compiles and links besides the library's own lists (GLFW's `cocoa_init.m` and `_GLFW_COCOA` on
/// macOS, `x11_init.c` on Linux).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CPlatformConfig {
    /// More C files under `native/` (and `.m` Objective-C ones under `darwin` and `ios`).
    pub sources: Vec<String>,
    /// More preprocessor definitions, after the library's.
    pub defines: Vec<(String, String)>,
    /// More include directories under `native/`, after the library's.
    pub includes: Vec<String>,
    /// The system libraries the bundled library itself needs (`gdi32`, `framework:Cocoa`), which
    /// the program's link adds.
    pub links: Vec<String>,
}

/// The directory of a package holding what its `sources` libraries are built from: all of it
/// is distributed with the package, and a change in it rebuilds them.
pub const C_SOURCES_DIR: &str = "native";

impl Manifest {
    /// Whether the package ships libraries it builds: C `sources` or a Rust `crate`.
    pub fn has_c_sources(&self) -> bool {
        (self.c_libraries.iter().flatten()).any(|(_, lib)| lib.is_built())
    }

    /// The libraries the package builds for `triple` (from `sources` or a `crate`), by name.
    pub fn c_source_libraries<'a>(
        &'a self,
        triple: &'a str,
    ) -> impl Iterator<Item = (&'a String, &'a CLibraryConfig)> {
        self.c_libraries
            .iter()
            .flatten()
            .filter(move |(_, lib)| lib.is_built_for(triple))
    }

    /// Whether the package publishes prebuilt libraries: it builds some.
    pub fn has_bundles(&self) -> bool {
        self.has_c_sources()
    }

    /// Whether the package has native code: C declarations (`native.c`). Such a package is
    /// installed only when the program allows it (`allowNative`).
    pub fn has_native_code(&self) -> bool {
        self.c_libraries.is_some()
    }
}

impl CLibraryConfig {
    /// Whether the package builds the library: from C `sources` (its own or those of some of its
    /// `platforms`) or a Rust `crate`, not a `system` library.
    pub fn is_built(&self) -> bool {
        self.has_sources() || self.crate_dir.is_some()
    }

    /// Whether the library has C files for some target.
    pub fn has_sources(&self) -> bool {
        !self.sources.is_empty() || self.platforms.iter().any(|(_, p)| !p.sources.is_empty())
    }

    /// Whether the package builds the library for `triple`. One whose C files are all under
    /// `platforms` is there only on the targets that one of those with files names.
    pub fn is_built_for(&self, triple: &str) -> bool {
        !self.sources.is_empty()
            || self.crate_dir.is_some()
            || self.platforms_for(triple).any(|p| !p.sources.is_empty())
    }

    /// The conditions of `platforms`, in the order written, where the library's own `sources` are all
    /// that a build for `triple` has of it: none of them is the target's.
    pub fn platforms_without(&self, triple: &str) -> Vec<&str> {
        match self.platforms_for(triple).next() {
            Some(_) => vec![],
            None => (self.platforms.iter()).map(|(c, _)| c.as_str()).collect(),
        }
    }

    /// The system library a build for `triple` links: the first `system` entry whose condition
    /// the build has (`None`: the library has none for that target).
    pub fn system_for(&self, triple: &str) -> Option<&str> {
        let conditions = crate::imports::conditions(triple, None);
        self.system
            .iter()
            .find(|(cond, _)| conditions.contains(cond))
            .map(|(_, lib)| lib.as_str())
    }

    /// The `platforms` entries a build for `triple` has the condition of: every one, in the
    /// order written. Where a library says what it does on iOS (`ios`), what it does on macOS
    /// (`darwin`) is not added to that, and so for Android and Linux.
    fn platforms_for(&self, triple: &str) -> impl Iterator<Item = &CPlatformConfig> {
        let mut conditions = crate::imports::conditions(triple, None);
        for (own, general) in crate::imports::REFINED {
            let has = |c: &str| self.platforms.iter().any(|(cond, _)| cond == c);
            if conditions.iter().any(|c| c == own) && has(own) {
                conditions.retain(|c| c != general);
            }
        }
        (self.platforms.iter())
            .filter(move |(cond, _)| conditions.contains(cond))
            .map(|(_, platform)| platform)
    }

    /// The library as a build for `triple` compiles it: its `sources`, `defines` and `includes`,
    /// each followed by those of every `platforms` entry the build has, in the order written. A
    /// source listed again (in `sources` and an entry, or in two entries the build has) is
    /// compiled once, where it first appears: twice would define its symbols twice. The result
    /// has no `platforms`; a library without them is returned as it is.
    pub fn for_target(&self, triple: &str) -> CLibraryConfig {
        let mut out = CLibraryConfig {
            platforms: Vec::new(),
            ..self.clone()
        };
        for platform in self.platforms_for(triple) {
            for source in &platform.sources {
                if !out.sources.contains(source) {
                    out.sources.push(source.clone());
                }
            }
            out.defines.extend(platform.defines.iter().cloned());
            out.includes.extend(platform.includes.iter().cloned());
        }
        out
    }

    /// The system libraries the library built from `sources` needs on `triple` (`platforms`'
    /// `links`): each once, in the order written.
    pub fn links_for(&self, triple: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for link in self.platforms_for(triple).flat_map(|p| &p.links) {
            if !out.contains(link) {
                out.push(link.clone());
            }
        }
        out
    }
}
