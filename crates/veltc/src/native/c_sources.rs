//! The C libraries packages build from `sources` in a program (docs/internals/design/c-ffi.md
//! "Where libraries come from"): a program's declarations name them (`bundled:<package>/<library>`
//! among its system libraries, which a build's stamp keeps), and the link or the dev host asks here
//! for their files. A package built here has them built now, by its bundle's key: a changed source
//! rebuilds, whether or not the program's own files changed, and an unchanged one costs a hash.

use std::path::PathBuf;
use velt_common::target::System;

use vpm::graph::{CBundle, GraphPackage};
use vpm::native::c_build::{self, CBuildRequest};
use vpm::native::{NativeLib, NativeOrigin};
use vpm::{Manifest, PackageGraph};

const BUNDLED: &str = "bundled:";

/// What [`super::c_links`] holds for a C library of `package` built from `sources`.
pub(super) fn entry(package: &str, library: &str) -> String {
    format!("{BUNDLED}{package}/{library}")
}

/// The entries of `c_libs` that name a system library (not one built from `sources`, nor
/// [`super::c_decls::DECLARES_C`]).
pub fn system_libraries(c_libs: &[String]) -> Vec<String> {
    (c_libs.iter())
        .filter(|l| !l.starts_with(BUNDLED) && *l != super::c_decls::DECLARES_C)
        .cloned()
        .collect()
}

/// Says that the first C library built for `target` on this machine takes longer: zig builds the
/// target's C runtime with it.
pub fn first_for_target(target: &str) {
    crate::style::status(
        "Building",
        &format!("the C runtime for {target}, kept for later builds (this can take a few minutes)"),
    );
}

/// Says that a program with the C library `library` of `package` runs only where Visual C++'s
/// redistributable is, as its DLL needs `dlls` of that.
pub fn needs_redistributable(package: &str, library: &str, dlls: &[String]) {
    crate::style::warning(&format!(
        "the DLL of `{package}`'s C library `{library}` needs {}: programs with it start only where the Visual C++ redistributable is installed (its crate asks for that runtime, or links a library that does)",
        dlls.join(" and ")
    ));
}

/// The libraries of `c_libs` built from `sources`: each one's package and name.
pub(super) fn built(c_libs: &[String]) -> impl Iterator<Item = (&str, &str)> {
    (c_libs.iter()).filter_map(|l| l.strip_prefix(BUNDLED)?.rsplit_once('/'))
}

/// Is a library of `c_libs` built from `sources`?
pub fn are_built(c_libs: &[String]) -> bool {
    c_libs.iter().any(|l| l.starts_with(BUNDLED))
}

/// A manifest may have gained a crate since the graph was read. Leave this package
/// to the ordinary build in that case. The other packages share the same stop signal.
pub(super) fn build_beside(
    package: &GraphPackage,
    target: &str,
    stop: &c_build::Stop,
) -> Result<(), String> {
    let Some(CBundle::FromSource(out)) = &package.c_bundle else {
        return Ok(());
    };
    let manifest = Manifest::installed_at(&package.root)?;
    if !manifest
        .c_source_libraries(target)
        .any(|(_, lib)| lib.crate_dir.is_some())
    {
        build(package, target, out, &manifest, stop)?;
    }
    Ok(())
}

/// The bundle of `package` for `target`: published, or built here.
fn bundle_of(package: &GraphPackage, target: &str) -> Result<NativeLib, String> {
    match &package.c_bundle {
        Some(CBundle::Prebuilt(lib)) => Ok((**lib).clone()),
        Some(CBundle::FromSource(out)) => {
            let manifest = Manifest::installed_at(&package.root)?;
            build(package, target, out, &manifest, &Default::default())
        }
        None => Err(format!(
            "package `{}` has no bundle of its C libraries for {target}",
            package.name
        )),
    }
}

fn build(
    package: &GraphPackage,
    target: &str,
    out: &std::path::Path,
    manifest: &Manifest,
    stop: &c_build::Stop,
) -> Result<NativeLib, String> {
    c_build::build(CBuildRequest {
        root: &package.root,
        manifest,
        target,
        out,
        origin: NativeOrigin::BuiltFromSource,
        velt_h: velt_h_dir().as_deref(),
        // Nobody asked for this build, and it can take half a minute.
        compiling: &|| {
            if package.fetched {
                let version = &manifest.package.version;
                crate::style::status(
                    "Building",
                    &format!(
                        "native library of `{}` {version} for {target}",
                        package.name
                    ),
                );
            }
        },
        first_for_target: &|| first_for_target(target),
        needs_redistributable: &|library, dlls| {
            needs_redistributable(&manifest.package.name, library, dlls);
        },
        stop,
        kept: Some(&InCache),
    })
}

/// The bundles of C libraries in the build cache, for every checkout that has the same sources.
struct InCache;

impl c_build::Kept for InCache {
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        crate::build_cache::cache()?.get_key(KIND, &of_this_velt(key))
    }

    fn put(&self, key: &str, packed: &[u8]) {
        if let Some(cache) = crate::build_cache::cache() {
            cache.put_key(KIND, &of_this_velt(key), packed);
        }
    }
}

fn of_this_velt(key: &str) -> velt_build_cache::Key {
    let velt = crate::build_cache::compiler_identity();
    velt_build_cache::Key::of(&[&velt.0, key.as_bytes()])
}

/// The build cache's kind of entry.
const KIND: &str = "c-bundle";

/// A program's C libraries as its link or its host takes them.
pub struct Linked {
    /// The files of those packages build.
    pub native: Vec<velt_link::NativeLink>,
    /// The program's `c_libs` and the system libraries that those need besides.
    pub c_libs: Vec<String>,
}

/// The libraries of `c_libs` packages build and those of the same package that they call, each before
/// the ones it calls, with its bundle.
struct Bundled<'g> {
    package: &'g GraphPackage,
    bundle: NativeLib,
    libraries: Vec<String>,
}

fn bundled<'g>(
    graph: Option<&'g PackageGraph>,
    c_libs: &[String],
    target: &str,
) -> Result<Vec<Bundled<'g>>, String> {
    // This thread waits.
    c_build::leave_cores(0);
    // Each package once, with every library of it that is named.
    let mut packages: Vec<(&str, Vec<&str>)> = Vec::new();
    for named in c_libs.iter().filter_map(|l| l.strip_prefix(BUNDLED)) {
        let Some((package, library)) = named.rsplit_once('/') else {
            return Err(format!("ICE: `{named}` is no bundled C library"));
        };
        match packages.iter_mut().find(|(p, _)| *p == package) {
            Some((_, libraries)) => libraries.push(library),
            None => packages.push((package, vec![library])),
        }
    }
    let mut out = Vec::new();
    for (name, named) in packages {
        let found = graph.and_then(|g| g.packages().iter().find(|p| p.name == name));
        let Some(package) = found else {
            return Err(format!(
                "package `{name}`, whose C library `{}` the program calls, is not in its dependencies",
                named[0]
            ));
        };
        // Built beside the check, mostly. Asked for again: a source may have changed since.
        if let Some(CBundle::FromSource(out)) = &package.c_bundle {
            super::ahead::finish(out)?;
        }
        let bundle = bundle_of(package, target)?;
        if let Some(library) = named.iter().find(|l| !bundle.meta.c.contains_key(**l)) {
            return Err(format!(
                "package `{name}`'s bundle has no C library `{library}`"
            ));
        }
        let libraries = bundle.with_called(&named)?;
        let libraries = libraries.into_iter().map(str::to_string).collect();
        out.push(Bundled {
            package,
            bundle,
            libraries,
        });
    }
    Ok(out)
}

/// What the linker adds for the libraries of `c_libs` built from `sources`: the shared library in
/// debug builds, and the static one in release builds so the executable stays self-contained
/// (where there is one: not on Windows). A musl program is static, and one for iOS or Android has no
/// directory its libraries could be in but its app's: always that. With a library go
/// those of its package that it calls, and the system libraries each needs: the package's
/// `links`, and for a static one those its shared library is linked with.
pub fn links(
    graph: Option<&PackageGraph>,
    c_libs: &[String],
    release: bool,
    target: &str,
) -> Result<Linked, String> {
    let mut out = Linked {
        native: Vec::new(),
        c_libs: c_libs.to_vec(),
    };
    let wanted = release
        || target.contains("-musl")
        || matches!(
            System::of(target),
            Some(System::Ios { .. } | System::Android)
        );
    for of in bundled(graph, c_libs, target)? {
        for library in &of.libraries {
            let files = &of.bundle.meta.c[library];
            let path = |file: &String| of.bundle.dir.join(file);
            let static_obj = files.static_lib.as_ref().filter(|_| wanted).map(path);
            let declared = of.package.c_libraries.get(library);
            let mut system = declared.map_or(vec![], |lib| lib.links_for(target));
            if static_obj.is_some() {
                system.extend(of.bundle.system_libraries(library)?);
            }
            for library in system {
                if !out.c_libs.contains(&library) {
                    out.c_libs.push(library);
                }
            }
            out.native.push(velt_link::NativeLink {
                shared: path(&files.shared),
                import_lib: files.import_lib.as_ref().map(path),
                static_obj,
            });
        }
    }
    Ok(out)
}

/// The libraries `velt dev` loads for `c_libs`, on this machine: the system's, and the shared ones packages
/// build, each after those it calls.
pub fn dev_libraries(
    graph: Option<&PackageGraph>,
    c_libs: &[String],
) -> Result<(Vec<String>, Vec<PathBuf>), String> {
    let found = links(graph, c_libs, false, &velt_codegen_cl::host_triple())?;
    let files = found.native.into_iter().rev().map(|n| n.shared).collect();
    Ok((system_libraries(&found.c_libs), files))
}

/// The directory of std's velt.h (std/ffi/include), which C sources include as `<velt.h>` and the
/// header check reads (#2187 step 6); `None` without std or the file.
pub fn velt_h_dir() -> Option<std::path::PathBuf> {
    let dir = velt_loader::std_root()?.join("ffi").join("include");
    dir.join(vpm::native::c_build::VELT_H)
        .is_file()
        .then_some(dir)
}
