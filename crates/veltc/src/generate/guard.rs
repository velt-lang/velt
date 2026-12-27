//! Generators that need generated code to be built: a host's own build that reaches a generated
//! function is a cycle (std's generators use none). Builds of hosts in other threads of this
//! process (parallel builds) are not. A JIT host (a child process) inherits the depth.

use std::process::Command;

const DEPTH_ENV: &str = "VELT_GENERATE_DEPTH";
const MAX_DEPTH: usize = 4;

fn depth_from_env() -> usize {
    std::env::var(DEPTH_ENV)
        .ok()
        .and_then(|d| d.parse().ok())
        .unwrap_or(0)
}

/// Whether running a host now is a cycle: `nested` (this build is a host's own) or too deep.
pub fn building(nested: bool) -> bool {
    nested || depth_from_env() >= MAX_DEPTH
}

/// Give a JIT host process the depth of its build.
pub fn pass_depth(cmd: &mut Command) {
    cmd.env(DEPTH_ENV, (depth_from_env() + 1).to_string());
}
