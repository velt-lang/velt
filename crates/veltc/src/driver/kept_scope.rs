//! Which versions of compiled functions a build may look at, and add to
//! (`velt_build_cache::versions`, #5249): the key of a scope.
//!
//! A scope is everything a version depends on that is no answer about the program: who compiles,
//! for what and how ([`Settings`]), and the sources the function is from. Std's functions are one
//! scope, each package's another, whose key has those of all the packages it imports: a change
//! anywhere below a package gives it a scope of its own.
//!
//! Only a debug build by Cranelift for a native target has settings: `velt dev`'s JIT, release
//! builds, LLVM and WebAssembly neither read nor write versions, whoever asks ([`Settings::of`]).

use velt_build_cache::{Key, KeyHasher};
use velt_vir::LowerOptions;

use super::BuildOptions;
use crate::backend::Backend;

/// Changes when what a version holds, or what these keys are made of, does.
const FORMAT: &[u8] = b"velt kept versions 1";

/// Variables that change what a build says, or how it goes about its kept functions, and no code.
const ONLY_SHOWN: &[&str] = &[
    "VELT_LOWER_PROFILE",
    "VELT_PROGRAM_PARTS",
    "VELT_KEPT_FROM_FIRST",
    "VELT_KEPT_STRICT",
    "VELT_KEPT_SPOIL",
];

/// What is the same for all scopes of a build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Settings(Key);

/// A package as its scope's key has it.
pub(super) struct Package<'a> {
    pub name: &'a str,
    /// Each of its files, by its path below the package's root, with the hash of its contents.
    pub files: &'a [(String, String)],
    /// The packages it imports, by the name it imports each under.
    pub imports: &'a [(String, Key)],
}

impl Settings {
    /// The settings of the build of `opts`, which lowers with `lower`: `None` when it keeps no
    /// versions.
    pub fn of(opts: &BuildOptions, lower: &LowerOptions) -> Option<Settings> {
        let env = super::stamp::velt_env().into_iter();
        let env: Vec<_> = env.filter(|(k, _)| !ONLY_SHOWN.contains(&&**k)).collect();
        Settings::with_env(opts, lower, &env)
    }

    /// [`Self::of`] with the environment's `VELT_*` variables that can change a build.
    fn with_env(
        opts: &BuildOptions,
        lower: &LowerOptions,
        env: &[(String, String)],
    ) -> Option<Settings> {
        // Every field by name: a new option doesn't compile until it is decided here.
        let LowerOptions {
            // Names the files of positions; a version's own are in its record.
            source_map: _,
            std_root,
            cell_checks,
            debug_info,
            debug_std,
            target: _,
            shapes,
            no_cpu_extensions,
            // Where the counted types start from, not what they come to.
            counted_seed: _,
            native_threads,
            jit,
            heap_hooks,
            heap_checks,
            // Print or record only.
            cycle_sites: _,
            debug_report: _,
            executor_object,
            entries,
            asked: _,
            kept: _,
        } = *lower;
        let target = opts.target();
        let native =
            Backend::of_build(opts) == Backend::Cranelift && !velt_codegen_llvm::is_wasm(&target);
        let plain = !opts.release && !opts.report_numbers && opts.host.is_none();
        if jit || entries || !native || !plain {
            return None;
        }
        let mut h = KeyHasher::new();
        h.part(FORMAT);
        h.part(&crate::build_cache::compiler_identity().0);
        h.part(target.as_bytes());
        // `None` and a CPU of that name are not the same.
        h.part(format!("{:?}", opts.cpu).as_bytes());
        h.part(format!("{std_root:?}").as_bytes());
        h.part(&[
            u8::from(cell_checks),
            u8::from(debug_info),
            u8::from(debug_std),
            u8::from(shapes),
            u8::from(no_cpu_extensions),
            u8::from(heap_hooks),
            u8::from(heap_checks),
            u8::from(executor_object),
            u8::from(super::debug_runtime()),
            u8::from(opts.has_line_info()),
        ]);
        h.part(format!("{native_threads:?}").as_bytes());
        h.part(format!("{env:?}").as_bytes());
        Some(Settings(h.finish()))
    }

    /// The scope of std's functions; `sources` is `units_key::std_sources`.
    pub fn std(&self, sources: &Key) -> Key {
        let mut h = self.hasher(b"std");
        h.part(&sources.0);
        h.finish()
    }

    /// The scope of `package`'s functions, over the scope `std` of the std it is compiled with.
    /// `defines` are the build's `define` values, which stand in for names in any package's source.
    pub fn package(&self, std: &Key, defines: &[(String, String)], package: &Package) -> Key {
        let mut h = self.hasher(b"package");
        h.part(&std.0);
        let mut lists = |what: &[(&str, &[u8])]| {
            h.part(&(what.len() as u64).to_le_bytes());
            for (name, value) in what {
                h.part(name.as_bytes());
                h.part(value);
            }
        };
        let texts = |list: &'_ [(String, String)]| -> Vec<(String, Vec<u8>)> {
            let mut list: Vec<_> = (list.iter())
                .map(|(a, b)| (a.clone(), b.clone().into_bytes()))
                .collect();
            list.sort();
            list
        };
        let mut imports: Vec<(String, Vec<u8>)> = (package.imports.iter())
            .map(|(name, key)| (name.clone(), key.0.to_vec()))
            .collect();
        imports.sort();
        for list in [
            vec![(package.name.to_string(), vec![])],
            texts(defines),
            texts(package.files),
            imports,
        ] {
            let list: Vec<_> = list.iter().map(|(a, b)| (&a[..], &b[..])).collect();
            lists(&list);
        }
        h.finish()
    }

    fn hasher(&self, what: &[u8]) -> KeyHasher {
        let mut h = KeyHasher::new();
        h.part(what);
        h.part(&self.0 .0);
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Emit;

    fn opts() -> BuildOptions {
        BuildOptions {
            target: Some("x86_64-unknown-linux-gnu".into()),
            backend: Some(Backend::Cranelift),
            ..BuildOptions::default()
        }
    }

    fn of(opts: &BuildOptions, lower: &LowerOptions) -> Option<Settings> {
        Settings::with_env(opts, lower, &[])
    }

    /// A build that isn't a debug build by Cranelift for a native target has none.
    #[test]
    fn only_a_native_debug_build_by_cranelift_keeps_versions() {
        let lower = LowerOptions::default();
        assert!(of(&opts(), &lower).is_some());
        let mut others = vec![opts(); 5];
        others[0].release = true;
        others[1].backend = Some(Backend::Llvm);
        others[2].target = Some("wasm32-wasip1".into());
        others[3].emit = Emit::Llvm;
        others[4].report_numbers = true;
        for (i, o) in others.iter().enumerate() {
            assert_eq!(of(o, &lower), None, "{i}");
        }
        let jit = LowerOptions { jit: true, ..lower };
        assert_eq!(of(&opts(), &jit), None);
        let entries = LowerOptions {
            entries: true,
            ..lower
        };
        assert_eq!(of(&opts(), &entries), None);
    }

    /// Each setting that can change a function gives other scopes.
    #[test]
    fn every_setting_is_in_the_key() {
        let l = LowerOptions::default();
        let threads = [("ssl".to_string(), 4)];
        let lowers = [
            l,
            LowerOptions {
                cell_checks: true,
                ..l
            },
            LowerOptions {
                debug_info: true,
                ..l
            },
            LowerOptions {
                debug_std: true,
                ..l
            },
            LowerOptions { shapes: true, ..l },
            LowerOptions {
                no_cpu_extensions: true,
                ..l
            },
            LowerOptions {
                heap_hooks: true,
                ..l
            },
            LowerOptions {
                heap_checks: true,
                ..l
            },
            LowerOptions {
                executor_object: true,
                ..l
            },
            LowerOptions {
                native_threads: &threads,
                ..l
            },
            LowerOptions {
                std_root: Some("/std".as_ref()),
                ..l
            },
        ];
        let mut keys: Vec<_> = lowers.iter().map(|l| of(&opts(), l).unwrap()).collect();
        let mut other = opts();
        other.cpu = Some("native".into());
        keys.push(of(&other, &l).unwrap());
        let mut other = opts();
        other.target = Some("aarch64-apple-darwin".into());
        keys.push(of(&other, &l).unwrap());
        let env = [("VELT_SHAPES".to_string(), "off".to_string())];
        keys.push(Settings::with_env(&opts(), &l, &env).unwrap());
        // How a user asks for `debug_std`.
        let env = [("VELT_DEBUG_STD".to_string(), "1".to_string())];
        keys.push(Settings::with_env(&opts(), &l, &env).unwrap());
        for (i, a) in keys.iter().enumerate() {
            assert_eq!(keys.iter().position(|b| a == b), Some(i));
        }
        assert_eq!(keys[0], of(&opts(), &l).unwrap());
    }

    /// A package's scope changes with its files, with a file's name, with what the build defines
    /// and with anything it imports, however far below; the order of the lists says nothing.
    #[test]
    fn a_packages_scope_is_of_all_it_is_made_from() {
        let s = of(&opts(), &LowerOptions::default()).unwrap();
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        let std = s.std(&Key([1; 32]));
        assert_ne!(std, s.std(&Key([2; 32])));
        let files = [pair("a.velt", "1"), pair("b.velt", "2")];
        let key =
            |std: &Key, defines: &[(String, String)], files: &[(String, String)], low: &str| {
                let below = s.package(
                    std,
                    defines,
                    &Package {
                        name: "low",
                        files: &[pair("low.velt", low)],
                        imports: &[],
                    },
                );
                let middle = s.package(
                    std,
                    defines,
                    &Package {
                        name: "middle",
                        files: &[],
                        imports: &[("low".into(), below)],
                    },
                );
                s.package(
                    std,
                    defines,
                    &Package {
                        name: "top",
                        files,
                        imports: &[("middle".into(), middle)],
                    },
                )
            };
        let keys = [
            key(&std, &[], &files, "1"),
            key(&s.std(&Key([2; 32])), &[], &files, "1"),
            key(&std, &[pair("X", "1")], &files, "1"),
            key(&std, &[], &[pair("a.velt", "1"), pair("b.velt", "3")], "1"),
            key(&std, &[], &[pair("a.velt", "1"), pair("c.velt", "2")], "1"),
            key(&std, &[], &files[..1], "1"),
            key(&std, &[], &files, "2"),
        ];
        for (i, a) in keys.iter().enumerate() {
            assert_eq!(keys.iter().position(|b| a == b), Some(i));
        }
        let turned = [files[1].clone(), files[0].clone()];
        assert_eq!(key(&std, &[], &turned, "1"), keys[0]);
    }
}
