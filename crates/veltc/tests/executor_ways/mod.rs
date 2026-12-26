//! The two ways a debug program has the executor in Velt (velt_common `std_hooks/prebuilt.rs`
//! `EXECUTOR`): compiled into it, as a build does while neither the build cache nor the toolchain
//! holds the executor's object, or from that object, as every build after `velt cache warm` and
//! those of an installed toolchain have it. The tests that look for the executor in a built
//! program run it both ways ([`WAYS`]), each told by its own marks ([`Way::has`]).

use std::process::Command;
use std::sync::Once;

/// Where a program's executor comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Compiled with the program.
    CompiledIn,
    /// Linked from its prebuilt object.
    Object,
}

/// Both, the object's last: what is built once more, or run again, is a user's usual build.
pub const WAYS: [Way; 2] = [Way::CompiledIn, Way::Object];

impl Way {
    /// Makes the `velt build` that `velt` starts take the executor this way.
    pub fn set(self, velt: &mut Command) {
        match self {
            Way::CompiledIn => velt.env("VELT_PREBUILT_HOOKS", "0"),
            Way::Object => {
                fill();
                velt.env_remove("VELT_PREBUILT_HOOKS")
            }
        };
    }

    /// Has `bin`, built this way, the executor's function `function` (`schedBlockOn`)? By its name,
    /// or by the symbol of its hook, which the object defines it under; a program that calls the
    /// executor's functions itself (`velt/fs` does) has it by name also beside the object. `None`
    /// where nothing tells: on Windows, where a PE file names no functions and a debug build's PDB
    /// only the exported ones, the panic locations its file's code carries do, of one compiled in.
    /// tests/prebuilt_executor_native.rs checks that a program links the object.
    pub fn has(self, bin: &[u8], function: &str) -> Option<bool> {
        let found = |mark: &str| bin.windows(mark.len()).any(|w| w == mark.as_bytes());
        match (self, cfg!(windows)) {
            (Way::CompiledIn, true) => Some(found("std/lang/hooks/sched.velt:")),
            (Way::CompiledIn, false) => Some(found(function)),
            (Way::Object, true) => None,
            (Way::Object, false) => Some(found(&hook_symbol(function)) || found(function)),
        }
    }
}

/// The symbol of the hook `function` is: `velt_hook_sched_block_on`.
fn hook_symbol(function: &str) -> String {
    let mut symbol = "velt_hook_".to_string();
    for c in function.chars() {
        if c.is_ascii_uppercase() {
            symbol.push('_');
        }
        symbol.push(c.to_ascii_lowercase());
    }
    symbol
}

/// The executor's object in the build cache the builds here use, once per process: the first build
/// that misses it compiles and stores it.
fn fill() {
    static FILLED: Once = Once::new();
    FILLED.call_once(|| {
        let dir = crate::test_dir::TestDir::new();
        let src = "async function main() {\n  await sleep(1);\n}\n";
        std::fs::write(dir.path().join("fill.velt"), src).unwrap();
        let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "fill.velt"])
            .current_dir(dir.path())
            .env("VELT_PREBUILT_HOOKS", "fill")
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "filling the executor's object failed:\n{}",
            String::from_utf8_lossy(&o.stderr)
        );
    });
}
