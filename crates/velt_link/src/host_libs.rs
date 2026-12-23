//! The host's own libraries for the bundled linker (#5793): a kit ([`crate::kit`]) has only the
//! platform's libraries, so a program that links another one (`links: ["z"]`, `declare c("z")`)
//! has it searched where this machine's linker would, after the kit. Only a build for the host
//! does: another target's libraries aren't here.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::kit::{Arch, Kit, KitKind};
use crate::LinkRequest;

/// `ld.lld`'s `-L` arguments for the libraries `libs` (`-lz`) of a program, which the kit hasn't.
pub(crate) fn elf_search_args(req: &LinkRequest, arch: Arch, libs: &[OsString]) -> Vec<OsString> {
    if libs.is_empty() || !is_host(req) {
        return vec![];
    }
    let path = std::env::var_os("LIBRARY_PATH");
    (library_path(path.as_deref()).chain(linux_dirs(arch)))
        .filter(|d| d.is_dir())
        .map(|d| search_arg(&d))
        .collect()
}

/// `ld64.lld`'s arguments for the libraries and frameworks of a program that the kit hasn't:
/// the SDK of the Xcode command line tools as a second root, after the kit.
pub(crate) fn macho_search_args(req: &LinkRequest, kit: &Kit, libs: &[OsString]) -> Vec<OsString> {
    if !is_host(req) || in_macos_kit(kit, libs) {
        return vec![];
    }
    let path = std::env::var_os("LIBRARY_PATH");
    let mut args: Vec<OsString> = library_path(path.as_deref())
        .filter(|d| d.is_dir())
        .map(|d| search_arg(&d))
        .collect();
    if let Some(sdk) = macos_sdk() {
        args.extend(["-syslibroot".into(), sdk.into()]);
    }
    args
}

fn is_host(req: &LinkRequest) -> bool {
    crate::host::same_target(req.target, &crate::host::host_triple())
}

fn search_arg(dir: &Path) -> OsString {
    let mut arg = OsString::from("-L");
    arg.push(dir);
    arg
}

/// The directories of `$LIBRARY_PATH`, which `cc` searches first.
fn library_path(value: Option<&OsStr>) -> impl Iterator<Item = PathBuf> {
    let dirs: Vec<PathBuf> = value.map_or(vec![], |v| std::env::split_paths(v).collect());
    dirs.into_iter().filter(|d| !d.as_os_str().is_empty())
}

/// Where Linux distributions keep 64-bit libraries to link with: Debian's and Ubuntu's directories
/// first, then Fedora's, RHEL's and openSUSE's, then Arch's (elsewhere 32-bit ones or none).
fn linux_dirs(arch: Arch) -> impl Iterator<Item = PathBuf> {
    let multiarch = format!("{}-linux-gnu", arch.name());
    let debian = ["/usr/local/lib", "/lib", "/usr/lib"].map(|d| Path::new(d).join(&multiarch));
    let others = [
        "/usr/local/lib64",
        "/lib64",
        "/usr/lib64",
        "/usr/local/lib",
        "/lib",
        "/usr/lib",
    ];
    debian.into_iter().chain(others.map(PathBuf::from))
}

/// Does macOS kit `kit` have every library and framework of `libs`?
fn in_macos_kit(kit: &Kit, libs: &[OsString]) -> bool {
    debug_assert!(kit.kind == KitKind::MacOs);
    let mut libs = libs.iter().map(|l| l.to_string_lossy());
    while let Some(lib) = libs.next() {
        let file = match lib.strip_prefix("-l") {
            Some(name) => format!("usr/lib/lib{name}.tbd"),
            None => match libs.next() {
                Some(f) => format!("System/Library/Frameworks/{f}.framework/{f}.tbd"),
                None => return false,
            },
        };
        if !kit.dir.join(file).is_file() {
            return false;
        }
    }
    true
}

/// The macOS SDK: `$SDKROOT`, else that of the developer directory chosen (`$DEVELOPER_DIR`,
/// `xcode-select`) or of an Xcode or command line tools where they are installed. Looked up
/// without `xcrun`, which asks to install the tools where there are none.
fn macos_sdk() -> Option<PathBuf> {
    let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let developer = [
        env("DEVELOPER_DIR").map(PathBuf::from),
        Some("/var/db/xcode_select_link".into()),
        Some("/Library/Developer/CommandLineTools".into()),
        Some("/Applications/Xcode.app/Contents/Developer".into()),
    ];
    let sdks = developer.into_iter().flatten().flat_map(|d| {
        [
            d.join("SDKs/MacOSX.sdk"),
            d.join("Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk"),
        ]
    });
    (env("SDKROOT").map(PathBuf::from).into_iter().chain(sdks)).find(|d| d.join("usr/lib").is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_path_comes_first_without_its_empty_entries() {
        let value = std::env::join_paths(["/a", "", "/b"]).unwrap();
        let dirs: Vec<PathBuf> = library_path(Some(&value)).collect();
        assert_eq!(dirs, [PathBuf::from("/a"), PathBuf::from("/b")]);
        assert_eq!(library_path(None).count(), 0);
    }

    #[test]
    fn the_architecture_s_directories_come_before_the_shared_ones() {
        let dirs: Vec<PathBuf> = linux_dirs(Arch::Aarch64).collect();
        assert_eq!(dirs[1], Path::new("/lib/aarch64-linux-gnu"));
        let pos = |d: &str| dirs.iter().position(|x| x == Path::new(d)).unwrap();
        assert!(pos("/usr/lib64") < pos("/usr/lib"));
    }

    #[test]
    fn a_macos_kit_has_its_own_libraries_only() {
        let dir = std::env::temp_dir().join(format!("velt-host-libs-{}", std::process::id()));
        let framework = dir.join("System/Library/Frameworks/CoreFoundation.framework");
        std::fs::create_dir_all(&framework).unwrap();
        std::fs::write(framework.join("CoreFoundation.tbd"), "").unwrap();
        let kit = Kit {
            dir: dir.clone(),
            kind: KitKind::MacOs,
            arch: Arch::Aarch64,
        };
        let libs = |l: &[&str]| -> Vec<OsString> { l.iter().map(OsString::from).collect() };
        assert!(in_macos_kit(&kit, &[]));
        assert!(in_macos_kit(&kit, &libs(&["-framework", "CoreFoundation"])));
        assert!(!in_macos_kit(&kit, &libs(&["-framework", "Metal"])));
        assert!(!in_macos_kit(&kit, &libs(&["-lz"])));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
