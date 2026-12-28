//! The small program itself checks whole. Only its generator hosts use the prepared std.
//! The two packages have generators of their own. An edit changes only one of them.

mod no_window;
mod test_dir;

use std::path::Path;
use std::process::Command;

fn check(dir: &Path) -> Command {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.current_dir(dir)
        .arg("check")
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_UNITS_DISK", dir.join("units"))
        .env("VELT_CACHE_WARM", "off")
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_UNITS")
        .env_remove("VELT_UNITS_MAKE")
        .env_remove("VELT_STD_SUMMARY_EAGER");
    cmd
}

fn emitted(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files = vec![];
    let mut pending = vec![dir.to_owned()];
    while let Some(d) = pending.pop() {
        for entry in std::fs::read_dir(d).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let name = path
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                files.push((name, std::fs::read(path).unwrap()));
            }
        }
    }
    files.sort();
    assert!(!files.is_empty());
    files
}

#[test]
fn the_host_uses_stds_unit_and_falls_back_when_it_is_damaged() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("seed.velt"), "console.log(1);\n").unwrap();
    let made = check(dir)
        .arg("seed.velt")
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_BUILD_CACHE", "off")
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let unit = std::fs::read_dir(dir.join("units"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|s| s == "unit"))
        .expect("a prepared unit");

    let make = |name: &str, value: &str| {
        let pkg = dir.join(name);
        std::fs::create_dir_all(pkg.join("src")).unwrap();
        std::fs::write(
            pkg.join("package.velt"),
            format!(r#"export const pkg: Package = {{ name: "{name}", version: "0.1.0" }};"#),
        )
        .unwrap();
        std::fs::write(
            pkg.join("src/lib.velt"),
            format!(r#"export declare generated("./gen") function {name}<T>(): string;"#),
        )
        .unwrap();
        let generator = pkg.join("src/gen.velt");
        let source = r#"
import { InstanceRequest, Output } from "velt/generate";
export function NAME(req: InstanceRequest, out: Output): void {
  out.line(`return ${out.literal("VALUE " + req.model.type(req.args[0]).display)};`);
}
        "#;
        std::fs::write(
            &generator,
            source.replace("NAME", name).replace("VALUE", value),
        )
        .unwrap();
        generator
    };
    let generator = make("label", "first");
    make("title", "second");
    std::fs::write(
        dir.join("package.velt"),
        r#"export const pkg: Package = {
  name: "app", version: "0.1.0",
  dependencies: { label: { path: "./label" }, title: { path: "./title" } }
};"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("main.velt"),
        r#"
import { label } from "label";
import { title } from "title";
class User {}
console.log(label<User>(), title<User>());
"#,
    )
    .unwrap();

    let run = |name: &str, cache: &str, whole: bool, errors: bool| {
        let mut cmd = check(dir);
        cmd.arg("main.velt")
            .env("VELT_BUILD_CACHE", dir.join(cache).join("cache"))
            .env("VELT_EMIT_GENERATED", dir.join(name).join("generated"));
        if whole {
            cmd.env("VELT_UNITS", "off");
        }
        if !errors {
            cmd.env("VELT_UNITS_SAY", "1");
        } else {
            cmd.env_remove("VELT_UNITS_SAY");
        }
        let out = cmd.output().unwrap();
        let said = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(i32::from(errors)), "{said}");
        said
    };
    let loaded = "std's unit loaded from disk";
    let whole = run("whole", "whole", true, false);
    assert!(!whole.contains(loaded), "{whole}");
    let expected = emitted(&dir.join("whole/generated"));
    let said = run("served", "served", false, false);
    assert!(said.contains("checked whole, which costs less"), "{said}");
    assert_eq!(said.matches(loaded).count(), 2, "{said}");
    assert!(!said.contains("built whole-program"), "{said}");
    assert_eq!(emitted(&dir.join("served/generated")), expected);

    // Keep both the cached output and the executable hosts across the edit.
    let good = std::fs::read(&generator).unwrap();
    make("label", "updated");
    let said = run("edited", "served", false, false);
    assert!(said.contains(loaded), "{said}");
    let changed = emitted(&dir.join("edited/generated"));
    let contains = |s: &str| {
        changed
            .iter()
            .any(|(_, file)| String::from_utf8_lossy(file).contains(s))
    };
    assert!(contains("updated User") && contains("second User") && !contains("first User"));

    std::fs::write(&generator, "export function label(): void { missing(); }\n").unwrap();
    let error = run("bad-whole", "bad-whole", true, true);
    assert!(error.contains("missing"), "{error}");
    assert_eq!(run("bad-edit", "served", false, true), error);
    std::fs::write(&generator, good).unwrap();

    std::fs::write(unit, "damaged").unwrap();
    let said = run("damaged", "damaged", false, false);
    assert!(said.contains("std's unit on disk does not load"), "{said}");
    assert_eq!(emitted(&dir.join("damaged/generated")), expected);
}
