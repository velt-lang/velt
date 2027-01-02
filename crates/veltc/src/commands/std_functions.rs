//! `velt cache std-functions`: std's functions compiled ahead, for a toolchain to carry
//! (`driver/std_cache/carried.rs`).

use std::path::Path;
use std::process::{Command, Stdio};

use super::warm;

/// `velt cache std-functions --out <dir>`: compile std's `@noInline` functions, as the programs a toolchain
/// carries for warming up use them, into `<dir>/<target>.bin`, a toolchain's `lib/std-functions`
/// (`std_cache::carried`). For packaging a release: a program or a function that fails is an error.
pub fn command(out: &Path) -> Result<(), String> {
    let dir = warm::warm_dir().ok_or_else(warm::no_programs)?;
    let mut all = warm::programs(&dir, true);
    all.extend(warm::users(&dir));
    let work = out.join(format!("making-{}", std::process::id()));
    let (objects, built) = (work.join("objects"), work.join("built"));
    let said = |e: std::io::Error| format!("{}: {e}", work.display());
    std::fs::create_dir_all(&objects).map_err(said)?;
    std::fs::create_dir_all(&built).map_err(said)?;
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this velt: {e}"))?;
    let failed = warm::side_by_side(all.len(), warm::at_once(), |n| {
        let made = Command::new(&exe)
            .args(["build", "--release"])
            .arg(&all[n])
            .arg("-o")
            .arg((built.join(n.to_string())).with_extension(std::env::consts::EXE_EXTENSION))
            .env("VELT_BUILD_STAMP", "off")
            .env(crate::driver::COLLECT_FUNCTIONS, &objects)
            .env_remove(super::cpu::CPU_VAR)
            .stdin(Stdio::null())
            .output();
        let name = all[n].display();
        let said = match &made {
            Ok(made) => String::from_utf8_lossy(&made.stderr).into_owned(),
            Err(e) => e.to_string(),
        };
        let lacks = said.contains(crate::driver::NOT_COLLECTED);
        (lacks || !made.is_ok_and(|m| m.status.success())).then(|| format!("{name}: {said}"))
    });
    let failed: Vec<String> = failed.into_iter().flatten().collect();
    let target = crate::driver::BuildOptions::default().target();
    let packed = match failed.is_empty() {
        true => crate::driver::pack_functions(&objects, out, &target).map_err(said),
        false => Err(format!(
            "some of std's functions did not compile: {}",
            failed.join("; ")
        )),
    };
    let _ = std::fs::remove_dir_all(&work);
    let (count, size) = packed?;
    eprintln!(
        "velt: wrote {count} of std's functions ({} KB) to {}",
        size / 1024,
        out.display()
    );
    Ok(())
}
