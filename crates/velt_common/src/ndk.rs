//! Android's NDK on this machine: what compiles a package's C and Rust for Android, and has the
//! system's libraries beyond the C library's (`log`, `android`, `vulkan`) to link with. A program
//! without either needs none: its link kit stands in for the C library.
//!
//! An NDK keeps clang, the C headers and the stub libraries of every API level in
//! `toolchains/llvm/prebuilt/<host>` (developer.android.com/ndk/guides/other_build_systems); the SDK
//! manager puts NDKs at `$ANDROID_HOME/ndk/<version>` (developer.android.com/studio/projects/install-ndk).

use std::path::{Path, PathBuf};

/// The oldest Android a program runs on: the first whose C library has thread-local data of its own
/// (bionic's docs/elf-tls.md, which a program's and its libraries' code uses).
pub const API_LEVEL: u32 = 29;

/// What to do where there is no NDK.
pub const NEEDS: &str = "install Android's NDK (Android Studio's SDK manager, or \
    https://developer.android.com/ndk/downloads) and set ANDROID_NDK_HOME to its directory";

/// The variables that name an NDK, the first that is set.
const NAMED: [&str; 2] = ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"];

/// An NDK.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ndk {
    /// `toolchains/llvm/prebuilt/<host>`.
    toolchain: PathBuf,
    /// `29.0.14206865`, of its source.properties.
    pub revision: String,
}

impl Ndk {
    /// This machine's: the one a variable names, else the newest the SDK manager installed.
    pub fn find() -> Result<Ndk, String> {
        Ndk::find_by(&|name| {
            let value = std::env::var_os(name).filter(|v| !v.is_empty());
            value.map(PathBuf::from)
        })
    }

    fn find_by(variable: &dyn Fn(&str) -> Option<PathBuf>) -> Result<Ndk, String> {
        for name in NAMED {
            if let Some(dir) = variable(name) {
                return Ndk::open(&dir).ok_or_else(|| {
                    format!(
                        "{name} is `{}`, which is no NDK for this machine (it has no \
                         toolchains/llvm/prebuilt/<host>/bin/clang): {NEEDS}",
                        dir.display()
                    )
                });
            }
        }
        let sdk = variable("ANDROID_HOME").map(|sdk| sdk.join("ndk"));
        let installed = sdk.and_then(|dir| std::fs::read_dir(dir).ok());
        let installed = installed.into_iter().flatten().flatten();
        let newest = installed
            .filter_map(|entry| Ndk::open(&entry.path()))
            .max_by_key(Ndk::version);
        newest.ok_or_else(|| format!("no NDK was found: {NEEDS}"))
    }

    fn open(root: &Path) -> Option<Ndk> {
        let hosts = std::fs::read_dir(root.join("toolchains/llvm/prebuilt")).ok()?;
        let toolchain = (hosts.flatten().map(|host| host.path()))
            .find(|host| program(host, "clang").is_file())?;
        let about = std::fs::read_to_string(root.join("source.properties")).unwrap_or_default();
        let revision = (about.lines())
            .filter_map(|l| l.split_once('='))
            .find(|(name, _)| name.trim() == "Pkg.Revision")
            .map(|(_, value)| value.trim().to_string());
        Some(Ndk {
            toolchain,
            revision: revision.unwrap_or_default(),
        })
    }

    fn version(&self) -> Vec<u32> {
        let numbers = self.revision.split(|c: char| !c.is_ascii_digit());
        numbers.filter_map(|n| n.parse().ok()).collect()
    }

    /// The directory with its clang, clang's headers and the system's.
    pub fn toolchain(&self) -> &Path {
        &self.toolchain
    }

    /// One of its programs (`clang`, `llvm-ar`).
    pub fn program(&self, name: &str) -> PathBuf {
        program(&self.toolchain, name)
    }

    /// The directory with the system's headers and stub libraries.
    pub fn sysroot(&self) -> PathBuf {
        self.toolchain.join("sysroot")
    }

    /// The stub libraries of the system for programs of `target`, those of [`API_LEVEL`].
    pub fn libraries(&self, target: &str) -> PathBuf {
        let dir = self.sysroot().join("usr/lib").join(target.trim());
        dir.join(API_LEVEL.to_string())
    }
}

fn program(toolchain: &Path, name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    toolchain.join("bin").join(file)
}

/// `target` as the NDK's clang takes it, with the oldest system (`aarch64-linux-android29`).
pub fn clang_target(target: &str) -> String {
    format!("{}{API_LEVEL}", target.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ndk(root: &Path, revision: &str) {
        let clang = program(&root.join("toolchains/llvm/prebuilt/some-host"), "clang");
        std::fs::create_dir_all(clang.parent().unwrap()).unwrap();
        std::fs::write(clang, "").unwrap();
        let about = format!("Pkg.Desc = Android NDK\nPkg.Revision = {revision}\n");
        std::fs::write(root.join("source.properties"), about).unwrap();
    }

    #[test]
    fn the_ndk_is_the_named_one_or_the_newest_installed() {
        let dir = std::env::temp_dir().join(format!("velt-ndk-{}", std::process::id()));
        for (at, revision) in [
            ("sdk/ndk/9.1.2", "9.1.2"),
            ("sdk/ndk/29.0.1", "29.0.1"),
            ("own", "28.2.3"),
        ] {
            ndk(&dir.join(at), revision);
        }
        let find = |set: &[(&str, &str)]| {
            Ndk::find_by(&|name| {
                let found = set.iter().find(|(n, _)| *n == name);
                found.map(|(_, at)| dir.join(at))
            })
        };
        let newest = find(&[("ANDROID_HOME", "sdk")]).unwrap();
        assert_eq!(newest.revision, "29.0.1");
        let named = find(&[("ANDROID_HOME", "sdk"), ("ANDROID_NDK_ROOT", "own")]).unwrap();
        assert_eq!(named.revision, "28.2.3");
        let libraries = named.libraries("aarch64-linux-android");
        assert!(libraries.ends_with("sysroot/usr/lib/aarch64-linux-android/29"));
        // One that is named and isn't there is said, not passed over.
        let wrong = find(&[("ANDROID_HOME", "sdk"), ("ANDROID_NDK_HOME", "gone")]).unwrap_err();
        assert!(wrong.contains("ANDROID_NDK_HOME is"), "{wrong}");
        let none = find(&[]).unwrap_err();
        assert!(none.contains("no NDK was found"), "{none}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn clang_is_told_the_oldest_android() {
        assert_eq!(
            clang_target("aarch64-linux-android"),
            "aarch64-linux-android29"
        );
    }
}
