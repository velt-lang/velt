//! A package of velt's repository at another release's tag than the running velt's (driver
//! `other_release`): when it has errors, one line after them says what to write in package.velt.

mod no_window;
mod test_dir;
mod velt_cli;

use std::path::Path;

/// Where our packages are released (the text of vpm `other_release::REPOSITORY`); [`velt`] fetches it from a directory of the test's.
const OURS: &str = "https://github.com/velt-lang/velt";

const GOOD: &str = "export function route(path: string): string {\n  return `to ${path}`;\n}\n";
const OLD: &str = "export function route(path: string): string {\n  return path.length;\n}\n";
const PROGRAM: &str =
    "import { route } from \"velt/net/http/server\";\nconsole.log(route(\"/a\"));\n";

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn manifest(dir: &Path, name: &str, needs: &str) {
    let text = format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\", dependencies: {{ {needs} }} }};\n");
    put(&dir.join("package.velt"), &text);
}

fn git(dir: &Path, args: &[&str]) {
    let o = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(o.status.success(), "{o:?}");
}

/// `velt <args>` in `app`, a velt of release v0.2.0, or of none: its exit code and stderr.
fn velt(app: &Path, home: &Path, release: &str, args: &[&str]) -> (Option<i32>, String) {
    let o = velt_cli::command()
        .args(args)
        .current_dir(app)
        .env("VELT_HOME", home)
        .env("GIT_CONFIG_GLOBAL", home.join("gitconfig"))
        .env("VELT_BUILD_CACHE", home.join("build-cache"))
        .env("VELT_UNITS_RELEASE", release)
        // However quick a check is, its answer is kept.
        .env("VELT_CHECK_KEEP", "always")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    (o.status.code(), said)
}

const HINT: &str = "is the package of velt";

#[test]
fn errors_in_a_package_of_another_release_end_with_what_to_change() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let (ours, home) = (dir.join("ours"), dir.join("home"));
    // v0.1.0's code has an error for this velt, as has v0.2.0's own; v0.1.1's has none.
    manifest(&ours, "velt/net/http/server", "");
    put(&ours.join("src/lib.velt"), OLD);
    git(&ours, &["init", "-q", "-b", "main"]);
    git(&ours, &["add", "-A"]);
    git(&ours, &["commit", "-q", "-m", "old"]);
    git(&ours, &["tag", "v0.1.0"]);
    git(&ours, &["tag", "v0.2.0"]);
    put(&ours.join("src/lib.velt"), GOOD);
    git(&ours, &["commit", "-q", "-a", "-m", "good"]);
    git(&ours, &["tag", "v0.1.1"]);
    let path = ours.display().to_string().replace('\\', "/");
    let slash = if path.starts_with('/') { "" } else { "/" };
    let config = format!("[url \"file://{slash}{path}\"]\n\tinsteadOf = {OURS}\n");
    put(&home.join("gitconfig"), &config);
    // Also as the packages that this velt's release has elsewhere, under another name, or nowhere.
    for name in ["redis", "registry-cloudflare", "http-server"] {
        manifest(&ours.join("packages").join(name), name, "");
        put(&ours.join("packages").join(name).join("src/lib.velt"), OLD);
    }
    git(&ours, &["add", "-A"]);
    git(&ours, &["commit", "-q", "-m", "others"]);
    git(&ours, &["tag", "v0.1.2"]);
    let at = |tag: &str| format!("\"velt/net/http/server\": {{ git: \"{OURS}\", tag: \"{tag}\" }}");
    let app = dir.join("app");
    let write = |tag: &str, code: &str| {
        manifest(&app, "app", &at(tag));
        put(&app.join("src/main.velt"), code);
    };

    write("v0.1.0", PROGRAM);
    let last =
        "\n\nnote: `velt/net/http/server` is the package of velt v0.1.0, and this is velt v0.2.0: \
                 write `tag: \"v0.2.0\"` for it in package.velt, or run `velt +0.2.0 update`\n";
    for args in [
        &["check"][..],
        &["build", "src/main.velt"],
        &["run", "src/main.velt"],
    ] {
        let (code, said) = velt(&app, &home, "v0.2.0", args);
        assert_eq!(code, Some(1), "{args:?}\n{said}");
        let (errors, after) = said
            .split_once(last)
            .unwrap_or_else(|| panic!("{args:?}\n{said}"));
        assert!(errors.contains("lib.velt:2:"), "{args:?}\n{said}");
        assert!(!after.contains("error"), "{args:?}\n{said}");
        assert_eq!(said.matches(HINT).count(), 1, "{args:?}\n{said}");
    }
    // Asked again with nothing changed, when the last answer may be used.
    let (_, again) = velt(&app, &home, "v0.2.0", &["check"]);
    assert!(again.contains(last), "{again}");
    // A velt that is no release has none to name.
    let (code, said) = velt(&app, &home, "", &["check"]);
    assert!(code == Some(1) && !said.contains(HINT), "{said}");
    // The release's own package: nothing to change.
    write("v0.2.0", PROGRAM);
    let (code, said) = velt(&app, &home, "v0.2.0", &["check"]);
    assert!(code == Some(1) && !said.contains(HINT), "{said}");
    // An older one without errors, in a program without any, and with one of its own.
    write("v0.1.1", PROGRAM);
    let (code, said) = velt(&app, &home, "v0.2.0", &["check"]);
    assert!(code == Some(0) && !said.contains(HINT), "{said}");
    write(
        "v0.1.1",
        &format!("{PROGRAM}const wrong: number = \"text\";\n"),
    );
    let (code, said) = velt(&app, &home, "v0.2.0", &["check"]);
    assert!(code == Some(1) && said.contains("main.velt:3:"), "{said}");
    assert!(!said.contains(HINT), "{said}");

    // No tag of ours has these now, by that name: none is named.
    for (name, says) in [
        (
            "redis",
            "note: `redis` of velt v0.1.2 has moved to https://github.com/velt-lang/db and is now \
             `velt/db/redis`: take this entry out of package.velt, run `velt +0.2.0 update`, \
             then `velt add velt/db/redis`, and import from \"velt/db/redis\"\n",
        ),
        (
            "http-server",
            "note: `http-server` of velt v0.1.2 is now `velt/net/http/server`: write that name for it in \
             package.velt and in the imports, then run `velt +0.2.0 update`\n",
        ),
        (
            "registry-cloudflare",
            "note: `registry-cloudflare` is the package of velt v0.1.2, and this is velt v0.2.0, \
             which has no such package\n",
        ),
    ] {
        let place = format!("git: \"{OURS}\", tag: \"v0.1.2\", path: \"packages/{name}\"");
        manifest(&app, "app", &format!("\"{name}\": {{ {place} }}"));
        let code = PROGRAM.replace("velt/net/http/server", name);
        put(&app.join("src/main.velt"), &code);
        let (code, said) = velt(&app, &home, "v0.2.0", &["check"]);
        assert_eq!(code, Some(1), "{said}");
        assert!(said.contains(says) && !said.contains("tag:"), "{said}");
    }

    // Needed through two packages: the one in the program's own package.velt is named.
    let (between, inner) = (dir.join("between"), dir.join("inner"));
    manifest(&inner, "inner", &at("v0.1.0"));
    put(
        &inner.join("src/lib.velt"),
        "import { route } from \"velt/net/http/server\";\nexport function way(): string {\n  return route(\"/b\");\n}\n",
    );
    manifest(&between, "between", "inner: { path: \"../inner\" }");
    put(
        &between.join("src/lib.velt"),
        "export { way } from \"inner\";\n",
    );
    manifest(&app, "app", "between: { path: \"../between\" }");
    put(
        &app.join("src/main.velt"),
        "import { way } from \"between\";\nconsole.log(way());\n",
    );
    let (code, said) = velt(&app, &home, "v0.2.0", &["check"]);
    assert_eq!(code, Some(1), "{said}");
    let through =
        "note: `velt/net/http/server`, which `between` needs, is the package of velt v0.1.0, and \
                   this is velt v0.2.0: name a `between` made for velt v0.2.0 in package.velt\n";
    assert!(said.contains(through), "{said}");

    // Named in the workspace's file, for its members.
    let ws = dir.join("ws");
    put(
        &ws.join("velt.workspace.velt"),
        &format!(
            "export const workspace: Workspace = {{ members: [\"*\"], dependencies: {{ {} }} }};\n",
            at("v0.1.0")
        ),
    );
    manifest(
        &ws.join("app"),
        "app",
        "\"velt/net/http/server\": \"workspace\"",
    );
    put(&ws.join("app/src/main.velt"), PROGRAM);
    let (code, said) = velt(&ws.join("app"), &home, "v0.2.0", &["check"]);
    assert_eq!(code, Some(1), "{said}");
    let there = last.replace("in package.velt", "in velt.workspace.velt");
    assert!(said.contains(&there), "{said}");
}
