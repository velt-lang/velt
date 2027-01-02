//! Which operating system a target triple names, in one place: what links, generates code or
//! picks files per system asks [`System::of`], so a system that is not one of ours is never taken
//! for a relative of it (iOS for macOS, Android for Linux with glibc).
//!
//! A system velt doesn't build for yet is known here all the same: [`refusal`] says so, and is the
//! one line to change when it does.

/// The system a program for a target runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum System {
    Windows,
    MacOs,
    /// iOS and iPadOS: a device, or the simulator, whose programs are ordinary processes of a Mac
    /// linked against the simulator's own libraries.
    Ios {
        simulator: bool,
    },
    /// Linux with glibc or musl.
    Linux,
    /// The Linux kernel with Android's C library (bionic).
    Android,
    /// WebAssembly with WASI preview 1.
    Wasi,
    /// WebAssembly without a system: the browser, with JavaScript glue.
    Web,
}

impl System {
    /// The system of `triple`, `None` for one this compiler knows nothing of. The vendor is not
    /// looked at (`x86_64-linux-gnu`), and a version after the name is allowed
    /// (`arm64-apple-macosx11.0`, `aarch64-linux-android29`), as clang writes them.
    pub fn of(triple: &str) -> Option<System> {
        let mut parts = triple.trim().split('-');
        let arch = parts.next().unwrap_or_default();
        let rest: Vec<&str> = parts.collect();
        if arch.starts_with("wasm") {
            return match rest[..] {
                ["unknown", "unknown"] | ["unknown", "unknown", "threads"] => Some(System::Web),
                _ if rest.iter().any(|p| p.starts_with("wasi")) => Some(System::Wasi),
                _ => None,
            };
        }
        let at = rest.iter().position(|p| system_word(p).is_some())?;
        // What follows the system: the C library, or where the program runs.
        let environment = rest.get(at + 1).copied();
        match system_word(rest[at])? {
            "windows" => Some(System::Windows),
            "macos" => environment.is_none().then_some(System::MacOs),
            "ios" => match environment {
                // The only iOS on an Intel processor is the simulator, whatever its name says.
                None => Some(System::Ios {
                    simulator: arch == "x86_64",
                }),
                Some("sim" | "simulator") => Some(System::Ios { simulator: true }),
                // `macabi`: an iPad program for macOS (Mac Catalyst), a system of its own.
                Some(_) => None,
            },
            _ => match environment {
                None | Some("gnu" | "musl") => Some(System::Linux),
                Some(e) if e.starts_with("android") => Some(System::Android),
                Some(_) => None,
            },
        }
    }

    /// One of Apple's: Mach-O objects, libSystem, and Apple's variant of the C calling convention.
    pub fn is_apple(self) -> bool {
        matches!(self, System::MacOs | System::Ios { .. })
    }

    /// The Linux kernel: ELF objects and its system calls, whatever the C library.
    pub fn is_linux_kernel(self) -> bool {
        matches!(self, System::Linux | System::Android)
    }

    pub fn is_wasm(self) -> bool {
        matches!(self, System::Wasi | System::Web)
    }

    /// The system as a message names it.
    pub fn name(self) -> &'static str {
        match self {
            System::Windows => "Windows",
            System::MacOs => "macOS",
            System::Ios { simulator: false } => "iOS",
            System::Ios { simulator: true } => "the iOS simulator",
            System::Linux => "Linux",
            System::Android => "Android",
            System::Wasi => "WASI",
            System::Web => "the web",
        }
    }
}

/// The system a word of a triple names, without the version after it.
fn system_word(part: &str) -> Option<&'static str> {
    let name = part.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    match name {
        "windows" => Some("windows"),
        "darwin" | "macos" | "macosx" => Some("macos"),
        "ios" => Some("ios"),
        "linux" => Some("linux"),
        _ => None,
    }
}

/// The oldest iOS a program runs on, unless `$IPHONEOS_DEPLOYMENT_TARGET` says a newer one: the first
/// with a public wait on a word of memory (`os_sync_wait_on_address`, std/lang/hooks/ulock_ios.velt).
/// velt_support's build.rs has it too.
pub const IOS_OLDEST: (u16, u16) = (17, 4);

/// `triple` as clang takes it: an iOS one names the oldest system (`ios` as in
/// [`System::Ios`]), without which clang takes the one of the SDK it finds, and the simulator by
/// its whole name (`arm64-apple-ios17.4-simulator`; clang takes `-sim` for a device). Every other
/// triple is clang's already.
pub fn clang_triple(triple: &str, ios: &str) -> String {
    let Some(System::Ios { simulator }) = System::of(triple) else {
        return triple.to_string();
    };
    let arch = match triple.trim().split('-').next() {
        Some("x86_64") => "x86_64",
        _ => "arm64",
    };
    let environment = if simulator { "-simulator" } else { "" };
    format!("{arch}-apple-ios{ios}{environment}")
}

/// [`IOS_OLDEST`] as text.
pub fn ios_oldest() -> String {
    format!("{}.{}", IOS_OLDEST.0, IOS_OLDEST.1)
}

/// Why velt doesn't build for `triple`'s system, where that is a system it knows ([`System`]) but
/// has no linker setup and standard library for. `None` for the others: an unknown system and an
/// unsupported processor are refused where the triple is read.
pub fn refusal(triple: &str) -> Option<String> {
    let system = System::of(triple)?;
    let why = match system {
        // An Intel Mac's simulator.
        System::Ios { simulator: true } if triple.trim().starts_with("x86_64") => {
            return Some(format!(
                "unsupported target `{triple}`: velt builds for the iOS simulator of Macs with \
                 Apple silicon, `aarch64-apple-ios-sim`"
            ));
        }
        System::Ios { simulator: true } => return None,
        System::Ios { simulator: false } | System::Android => system.name(),
        _ => return None,
    };
    Some(format!(
        "unsupported target `{triple}`: velt does not build for {why}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_system_by_its_triples() {
        let ios = |simulator| Some(System::Ios { simulator });
        for (triple, system) in [
            ("x86_64-pc-windows-msvc", Some(System::Windows)),
            ("x86_64-pc-windows-gnu", Some(System::Windows)),
            ("x86_64-windows", Some(System::Windows)),
            ("aarch64-apple-darwin", Some(System::MacOs)),
            ("x86_64-apple-darwin24.1.0", Some(System::MacOs)),
            ("arm64-apple-macosx11.0", Some(System::MacOs)),
            ("aarch64-apple-macos", Some(System::MacOs)),
            ("aarch64-apple-ios", ios(false)),
            ("arm64-apple-ios17.4", ios(false)),
            ("aarch64-apple-ios-sim", ios(true)),
            ("arm64-apple-ios17.0-simulator", ios(true)),
            ("x86_64-apple-ios", ios(true)),
            ("x86_64-unknown-linux-gnu", Some(System::Linux)),
            ("aarch64-unknown-linux-musl", Some(System::Linux)),
            ("x86_64-linux-gnu", Some(System::Linux)),
            ("aarch64-unknown-linux", Some(System::Linux)),
            ("aarch64-linux-android", Some(System::Android)),
            ("aarch64-unknown-linux-android29", Some(System::Android)),
            ("x86_64-linux-android", Some(System::Android)),
            ("wasm32-wasip1", Some(System::Wasi)),
            ("wasm32-unknown-wasip1", Some(System::Wasi)),
            ("wasm32-unknown-unknown", Some(System::Web)),
            ("wasm32-unknown-unknown-threads", Some(System::Web)),
            // Relatives of ours that are systems of their own.
            ("aarch64-apple-ios-macabi", None),
            ("aarch64-apple-tvos", None),
            ("aarch64-apple-visionos-sim", None),
            ("aarch64-apple-watchos", None),
            ("aarch64-unknown-linux-ohos", None),
            ("x86_64-unknown-linux-gnux32", None),
            ("x86_64-unknown-freebsd", None),
            ("aarch64-apple", None),
            ("linux", None),
            ("", None),
        ] {
            assert_eq!(System::of(triple), system, "{triple}");
        }
    }

    #[test]
    fn clang_is_told_the_simulator_and_the_oldest_ios() {
        let named = |t| clang_triple(t, &ios_oldest());
        assert_eq!(
            named("aarch64-apple-ios-sim"),
            "arm64-apple-ios17.4-simulator"
        );
        assert_eq!(named("aarch64-apple-ios"), "arm64-apple-ios17.4");
        assert_eq!(named("x86_64-apple-ios"), "x86_64-apple-ios17.4-simulator");
        for same in ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu"] {
            assert_eq!(named(same), same);
        }
    }

    #[test]
    fn known_systems_without_support_are_refused_by_name() {
        for (triple, name) in [
            ("aarch64-apple-ios", "does not build for iOS"),
            ("x86_64-apple-ios", "`aarch64-apple-ios-sim`"),
            ("aarch64-linux-android", "does not build for Android"),
        ] {
            let why = refusal(triple).unwrap_or_default();
            assert!(why.contains(name) && why.contains(triple), "{why}");
        }
        for triple in [
            "x86_64-pc-windows-msvc",
            "aarch64-apple-darwin",
            "aarch64-apple-ios-sim",
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-musl",
            "wasm32-wasip1",
            "wasm32-unknown-unknown",
        ] {
            assert_eq!(refusal(triple), None);
        }
    }
}
