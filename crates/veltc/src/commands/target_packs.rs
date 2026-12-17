//! What `velt target` asks the compiler: the target packs there are (what `velt build --target`
//! needs to build for a platform other than this one, #856), where they go, and what is wrong with
//! one. `velt` downloads, checks, unpacks and removes them.

use std::path::Path;

use serde_json::{json, Value};
use velt_link::kit;

/// This machine's triple, the directory packs are installed in, and every release target with
/// its state, then the installed packs of other targets.
pub fn packs() -> Result<Value, String> {
    let dir = kit::targets_dir().ok_or("cannot find this toolchain's directory")?;
    Ok(packs_in(&dir, &velt_link::host_triple()))
}

fn packs_in(dir: &Path, host: &str) -> Value {
    let mut others: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                // `.<triple>.<pid>` directories are an `add` in progress (or one that died).
                .filter(|name| !name.starts_with('.') && installed(dir, name))
                .filter(|name| !kit::RELEASE_TARGETS.contains(&name.as_str()))
                .collect()
        })
        .unwrap_or_default();
    others.sort();
    let pack = |target: &str, release: bool| {
        let here = installed(dir, target);
        json!({
            "target": target,
            "release": release,
            "host": velt_link::same_target(target, host),
            "installed": here,
            "problem": here.then(|| problem(&dir.join(target), target)).flatten(),
        })
    };
    let packs: Vec<Value> = (kit::RELEASE_TARGETS.iter().map(|t| pack(t, true)))
        .chain(others.iter().map(|t| pack(t, false)))
        .collect();
    json!({ "host": host, "dir": dir.to_string_lossy(), "packs": packs })
}

/// Whether `target`'s directory holds a pack, complete or not: the link kit's stamp, or for WASI,
/// which has no kit, the runtime library.
fn installed(dir: &Path, target: &str) -> bool {
    let mark = match velt_link::wasm::WasmFlavor::from_triple(target) {
        Some(_) => velt_link::runtime_lib_name(target),
        None => kit::STAMP,
    };
    dir.join(target).join(mark).is_file()
}

/// What is wrong with the pack in `dir` for `target`, if anything: the runtime library must be
/// there, with the kit complete, or for WASI (which links with `wasm-ld`, not a kit) with
/// wasi-libc's files.
pub fn problem(dir: &Path, target: &str) -> Option<String> {
    let mut needs = vec![velt_link::runtime_lib_name(target)];
    if velt_link::wasm::WasmFlavor::from_triple(target).is_some() {
        needs.extend(velt_link::wasm::WASI_LIBC_FILES);
    } else if let Err(e) = kit::Kit::open(dir, target) {
        return Some(e);
    }
    let missing = needs.iter().map(|f| dir.join(f)).find(|p| !p.is_file())?;
    Some(format!("{} is missing", missing.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: &str = "x86_64-apple-darwin";

    fn write(dir: &Path, files: &[(&str, &str)]) {
        for (path, text) in files {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
    }

    fn macos_pack(dir: &Path) {
        for (_, path, _) in kit::MACOS_LIBS {
            write(dir, &[(path, "--- !tapi-tbd\n")]);
        }
        let stamp = kit::stamp_text(MAC);
        write(
            dir,
            &[(kit::STAMP, &stamp), ("libvelt_support.a", "!<arch>\n")],
        );
    }

    #[test]
    fn a_pack_is_complete_or_says_what_is_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(MAC);
        assert!(problem(&dir, MAC).is_some());
        macos_pack(&dir);
        assert_eq!(problem(&dir, MAC), None);
        std::fs::remove_file(dir.join("libvelt_support.a")).unwrap();
        assert!(problem(&dir, MAC).unwrap().contains("libvelt_support.a"));

        // WASI's pack has no link kit: its runtime and wasi-libc's files, all of them.
        let wasi = tmp.path().join("wasm32-wasip1");
        write(&wasi, &[("libvelt_support.a", ""), ("crt1-command.o", "")]);
        assert!(problem(&wasi, "wasm32-wasip1").unwrap().contains("libc.a"));
        write(&wasi, &[("libc.a", "")]);
        assert_eq!(problem(&wasi, "wasm32-wasip1"), None);
    }

    #[test]
    fn packs_and_their_state() {
        let tmp = tempfile::tempdir().unwrap();
        macos_pack(&tmp.path().join(MAC));
        write(
            &tmp.path().join("x86_64-unknown-linux-musl"),
            &[(kit::STAMP, "")],
        );
        write(
            &tmp.path().join("riscv64gc-unknown-linux-gnu"),
            &[(kit::STAMP, "")],
        );
        write(&tmp.path().join(".wasm32-wasip1.12"), &[(kit::STAMP, "")]);
        let all = packs_in(tmp.path(), "aarch64-apple-darwin");
        let packs = all["packs"].as_array().unwrap();
        let find = |t: &str| packs.iter().find(|p| p["target"] == t);
        assert_eq!(packs.len(), kit::RELEASE_TARGETS.len() + 1);
        assert_eq!(find("aarch64-apple-darwin").unwrap()["host"], true);
        let mac = find(MAC).unwrap();
        assert_eq!(
            (&mac["installed"], &mac["problem"]),
            (&json!(true), &json!(null))
        );
        let broken = find("x86_64-unknown-linux-musl").unwrap();
        assert!(broken["problem"].is_string(), "{broken}");
        assert_eq!(
            find("riscv64gc-unknown-linux-gnu").unwrap()["release"],
            false
        );
        let wasi = find("wasm32-wasip1").unwrap();
        assert_eq!(
            (&wasi["installed"], &wasi["problem"]),
            (&json!(false), &json!(null))
        );
        write(
            &tmp.path().join("wasm32-wasip1"),
            &[("libvelt_support.a", "")],
        );
        let all = packs_in(tmp.path(), "aarch64-apple-darwin");
        let wasi = (all["packs"].as_array().unwrap().iter())
            .find(|p| p["target"] == "wasm32-wasip1")
            .unwrap();
        assert_eq!(wasi["installed"], true);
        assert!(wasi["problem"].as_str().unwrap().contains("is missing"));
    }
}
