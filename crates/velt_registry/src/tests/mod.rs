//! The server end to end with vpm's client: publish over HTTP, resolve and install a dependent
//! package from the remote registry, and the upload checks.

use std::net::TcpListener;
use std::path::Path;

use velt_http::Server;
use vpm::{archive, InstallOptions, Locations};

use super::*;

/// A package whose manifest has `fields` after its name and version.
fn package(dir: &Path, name: &str, version: &str, fields: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let manifest = format!(
        "export const pkg: Package = {{ name: \"{name}\", version: \"{version}\", {fields} }};\n"
    );
    std::fs::write(dir.join("package.velt"), manifest).unwrap();
    std::fs::write(
        dir.join("src/lib.velt"),
        format!("export const V: i64 = 1; // {version}\n"),
    )
    .unwrap();
}

/// Serve `root`; with `user`, the registry has that user and the user's token is returned.
fn start(root: &Path, user: Option<&str>) -> (Server, String) {
    let token = user.map_or(String::new(), |u| auth::add_user(root, u).unwrap());
    let registry = Registry {
        root: root.to_path_buf(),
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = Server::start(listener, registry.handler(), MAX_ARCHIVE).unwrap();
    (server, token)
}

fn client(home: &Path, url: &str) -> Locations {
    let mut loc = Locations::under(home);
    loc.remote = Some(url.to_string());
    loc
}

#[test]
fn publish_and_install_over_http() {
    let tmp = tempfile::tempdir().unwrap();
    let (server, _) = start(&tmp.path().join("server"), None);
    let url = format!("http://{}", server.addr());
    let loc = client(&tmp.path().join("home"), &url);

    let lib = tmp.path().join("lib");
    package(&lib, "lib", "1.0.0", "");
    let entry = vpm::registry::publish(&lib, &loc).unwrap();
    assert!(vpm::registry::publish(&lib, &loc)
        .unwrap_err()
        .contains("already published"));
    package(&lib, "lib", "1.1.0", "");
    vpm::registry::publish(&lib, &loc).unwrap();
    let index = vpm::registry::read_index(&loc, "lib").unwrap().unwrap();
    assert_eq!(index.versions.len(), 2);
    assert_eq!(index.versions[0], entry);
    assert_eq!(vpm::registry::read_index(&loc, "nope").unwrap(), None);

    // An app on another "machine" (its own home/cache) names the registry in package.velt.
    let app = tmp.path().join("app");
    let fields = format!("registry: \"{url}\", dependencies: {{ lib: \"1\" }}");
    package(&app, "app", "0.1.0", &fields);
    let other = Locations::under(&tmp.path().join("home2"));
    let installed = vpm::install(&app, &other, InstallOptions::default()).unwrap();
    let locked = installed.lockfile.get("lib").unwrap();
    assert_eq!(locked.version, "1.1.0");
    let cached = tmp.path().join("home2/cache/lib-1.1.0/src/lib.velt");
    assert!(std::fs::read_to_string(cached).unwrap().contains("1.1.0"));
    let listing = velt_http::fetch("GET", &format!("{url}/"), &[], b"").unwrap();
    assert!(
        listing.body_text().contains("lib"),
        "{}",
        listing.body_text()
    );
    server.stop();
}

#[test]
fn uploads_are_checked() {
    let tmp = tempfile::tempdir().unwrap();
    let (server, token) = start(&tmp.path().join("server"), Some("alice"));
    let url = format!("http://{}", server.addr());
    let pkg = tmp.path().join("p");
    package(&pkg, "p", "1.0.0", "");
    let body = archive::pack(&pkg).unwrap();
    let sum = archive::checksum(&body).unwrap();
    let put = |path: &str, headers: &[(&str, &str)]| {
        velt_http::fetch("PUT", &format!("{url}/api/v1/{path}"), headers, &body).unwrap()
    };
    let bearer = format!("Bearer {token}");
    let auth = ("Authorization", bearer.as_str());
    assert_eq!(put("p/1.0.0", &[("X-Velt-Checksum", &sum)]).status, 401);
    assert_eq!(
        put("p/1.0.0", &[auth, ("X-Velt-Checksum", "sha256:0")]).status,
        400
    );
    let wrong = put("q/1.0.0", &[auth, ("X-Velt-Checksum", &sum)]);
    assert!(
        wrong.body_text().contains("not `q` 1.0.0"),
        "{}",
        wrong.body_text()
    );
    assert_eq!(
        put("p/1.0.0", &[auth, ("X-Velt-Checksum", &sum)]).status,
        201
    );
    assert_eq!(
        put("p/1.0.0", &[auth, ("X-Velt-Checksum", &sum)]).status,
        409
    );
    assert_eq!(
        put("../x/1.0.0", &[auth, ("X-Velt-Checksum", &sum)]).status,
        404
    );
    let got = velt_http::fetch("GET", &format!("{url}/api/v1/p/1.0.0"), &[], b"").unwrap();
    assert_eq!(archive::checksum(&got.body).unwrap(), sum);
    assert!(!tmp
        .path()
        .join("server/.staging")
        .read_dir()
        .unwrap()
        .any(|_| true));
    server.stop();
}

/// A bundle of package `n`'s C library `n` for Linux, its files holding `content`.
fn native_bundle(dir: &Path, content: &str) -> std::path::PathBuf {
    let target = "x86_64-unknown-linux-gnu";
    let b = dir.join(target);
    std::fs::create_dir_all(b.join("shared")).unwrap();
    std::fs::create_dir_all(b.join("static")).unwrap();
    let files = vpm::native::c_library_files("n", "n", target);
    std::fs::write(b.join(&files.shared), content).unwrap();
    let static_lib = files.static_lib.as_ref().unwrap();
    std::fs::write(b.join(static_lib), content).unwrap();
    let meta = vpm::native::NativeMeta {
        package: "n".into(),
        version: "1.0.0".into(),
        target: target.into(),
        abi: 0,
        exports: Default::default(),
        c: std::collections::BTreeMap::from([("n".into(), files)]),
    };
    std::fs::write(b.join("native.json"), meta.to_json()).unwrap();
    b
}

#[test]
fn native_libraries_over_http() {
    let target = "x86_64-unknown-linux-gnu";
    let tmp = tempfile::tempdir().unwrap();
    let (server, token) = start(&tmp.path().join("server"), Some("alice"));
    let url = format!("http://{}", server.addr());
    let loc = client(&tmp.path().join("home"), &url);

    let lib = tmp.path().join("n");
    let fields = format!(
        "native: {{ targets: [\"{target}\"], c: {{ n: {{ sources: [\"native/n.c\"], unchecked: true }} }} }}"
    );
    package(&lib, "n", "1.0.0", &fields);
    std::fs::create_dir_all(lib.join("native")).unwrap();
    std::fs::write(lib.join("native/n.c"), "int n_get(void) { return 1; }\n").unwrap();
    let bundle = native_bundle(&tmp.path().join("out"), "v1");
    let bundles = std::collections::BTreeMap::from([(target.to_string(), bundle.clone())]);
    std::env::set_var(vpm::remote::TOKEN_VAR, &token);
    let entry = vpm::registry::publish_with_native(&lib, &loc, &bundles).unwrap();
    assert_eq!(entry.native.len(), 1);

    // Another machine installs the prebuilt library.
    let app = tmp.path().join("app");
    package(
        &app,
        "app",
        "0.1.0",
        "allowNative: [\"n\"], dependencies: { n: \"1\" }",
    );
    let other = client(&tmp.path().join("home2"), &url);
    let opts = InstallOptions {
        target: Some(target.into()),
        ..Default::default()
    };
    let installed = vpm::install(&app, &other, opts).unwrap();
    let n = installed.graph.packages().iter().find(|p| p.name == "n");
    let Some(vpm::graph::CBundle::Prebuilt(native)) = n.and_then(|p| p.c_bundle.as_ref()) else {
        panic!("no prebuilt bundle of `n`");
    };
    let library = std::fs::read(native.dir.join(&native.meta.c["n"].shared)).unwrap();
    assert_eq!(library, b"v1");
    assert_eq!(installed.lockfile.get("n").unwrap().native, entry.native);

    // Uploads are checked: checksum, and a published target is never replaced.
    let path = format!("{url}/api/v1/n/1.0.0/native/{target}");
    let changed = native_bundle(&tmp.path().join("changed"), "v2");
    let body = vpm::native::bundle::pack(&changed).unwrap();
    let sum = vpm::native::bundle::checksum(&changed).unwrap();
    let bearer = format!("Bearer {token}");
    let auth = ("Authorization", bearer.as_str());
    let put = |headers: &[(&str, &str)]| velt_http::fetch("PUT", &path, headers, &body).unwrap();
    assert_eq!(put(&[auth, ("X-Velt-Checksum", "sha256:0")]).status, 400);
    assert_eq!(put(&[("X-Velt-Checksum", &sum)]).status, 401);
    assert_eq!(put(&[auth, ("X-Velt-Checksum", &sum)]).status, 409);
    let other_version = format!("{url}/api/v1/n/2.0.0/native/{target}");
    let resp = velt_http::fetch(
        "PUT",
        &other_version,
        &[auth, ("X-Velt-Checksum", &sum)],
        &body,
    );
    assert_eq!(resp.unwrap().status, 400); // the bundle names 1.0.0
    let unknown = format!("{url}/api/v1/n/1.0.0/native/sparc-sun-solaris");
    assert_eq!(
        velt_http::fetch("GET", &unknown, &[], b"").unwrap().status,
        400
    );
    server.stop();
}

#[test]
fn a_registry_written_by_an_older_velt() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("server");
    std::fs::create_dir_all(root.join("old")).unwrap();
    std::fs::write(root.join("old/index.toml"), "[[version]]\n").unwrap();
    // `velt registry serve` refuses the directory...
    let e = check_dir(&root).unwrap_err();
    assert!(e.contains("1 package(s) (old)"), "{e}");
    assert!(e.contains("`index.toml` and no `index.json`"), "{e}");
    // ...and a server started anyway names the problem instead of "no package", without the
    // registry's absolute path.
    let (server, _) = start(&root, None);
    let url = format!("http://{}", server.addr());
    let r = call("GET", &url, "old/index", "");
    assert_eq!(r.status, 500);
    let text = r.body_text();
    assert!(
        text.contains("is no longer read (the file is now `index.json`)"),
        "{text}"
    );
    assert!(!text.contains(&root.display().to_string()), "{text}");
    assert_eq!(call("GET", &url, "new/index", "").status, 404);
    server.stop();
    std::fs::write(root.join("old/index.json"), "{\"versions\": []}\n").unwrap();
    check_dir(&root).unwrap();
}

#[test]
fn names_the_current_rules_refuse_keep_the_server_from_starting() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("server");
    let index = |name: &str| {
        std::fs::create_dir_all(root.join(name)).unwrap();
        std::fs::write(root.join(name).join("index.json"), "{\"versions\": []}\n").unwrap();
    };
    index("fine");
    check_dir(&root).unwrap();
    // Published before the rules changed: an invalid name and a `-`/`_` pair.
    index("old--utils");
    index("my-pkg");
    index("my_pkg");
    let e = check_dir(&root).unwrap_err();
    assert!(
        e.contains("`old--utils` is no longer a valid package name"),
        "{e}"
    );
    assert!(
        e.contains("`my-pkg` and `my_pkg` differ only in `-` and `_`"),
        "{e}"
    );
    assert!(
        e.contains("rename or remove those package directories"),
        "{e}"
    );
    // A directory without an index is not a package.
    std::fs::remove_dir_all(root.join("old--utils")).unwrap();
    std::fs::remove_file(root.join("my_pkg").join("index.json")).unwrap();
    check_dir(&root).unwrap();
}

#[test]
fn user_names_have_their_own_rules() {
    for ok in ["rt", "native", "john_", "a--b", "sig-x"] {
        auth::check_user_name(ok).unwrap_or_else(|e| panic!("{ok}: {e}"));
    }
    for bad in ["Rt", "1a", "con", "a b"] {
        assert!(auth::check_user_name(bad).is_err(), "{bad}");
    }
}

/// A stub server answering every request with `content_type` and `body`.
fn stub(content_type: &'static str, body: &'static str) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let handler: velt_http::Handler =
        std::sync::Arc::new(move |_| Response::bytes(200, content_type, body.as_bytes().to_vec()));
    Server::start(listener, handler, MAX_ARCHIVE).unwrap()
}

#[test]
fn an_older_server_is_recognized_by_its_content_type() {
    let tmp = tempfile::tempdir().unwrap();
    let read = |server: &Server| {
        let loc = client(
            &tmp.path().join("home"),
            &format!("http://{}", server.addr()),
        );
        vpm::registry::read_index(&loc, "lib")
    };
    let old = stub(
        "application/toml; charset=utf-8",
        "[[version]]\nversion = \"1.0.0\"\n",
    );
    let e = read(&old).unwrap_err();
    assert!(e.contains("an older `velt registry serve`"), "{e}");
    old.stop();
    // Anything else that isn't JSON (a proxy's page, an empty body) is an invalid index.
    for (content_type, body) in [
        ("text/html", "<html>login</html>"),
        ("application/json", ""),
    ] {
        let other = stub(content_type, body);
        let e = read(&other).unwrap_err();
        assert!(e.contains("invalid registry index"), "{e}");
        assert!(!e.contains("older"), "{e}");
        other.stop();
    }
    let json = stub("application/json", "{\"versions\": []}");
    assert!(read(&json).unwrap().unwrap().versions.is_empty());
    json.stop();
}

/// A request to the server at `url` as the user with `token` (`""`: no token).
fn call(method: &str, url: &str, path: &str, token: &str) -> velt_http::Response {
    let bearer = format!("Bearer {token}");
    let headers: Vec<(&str, &str)> = match token {
        "" => vec![],
        _ => vec![("Authorization", bearer.as_str())],
    };
    velt_http::fetch(method, &format!("{url}/api/v1/{path}"), &headers, b"").unwrap()
}

/// Upload the package at `dir` as the user with `token` (without `$VELT_REGISTRY_TOKEN`, which
/// tests running in parallel would share).
fn upload(url: &str, dir: &Path, token: &str) -> velt_http::Response {
    let body = archive::pack(dir).unwrap();
    let sum = archive::checksum(&body).unwrap();
    let bearer = format!("Bearer {token}");
    let headers = [
        ("X-Velt-Checksum", sum.as_str()),
        ("Authorization", &bearer),
    ];
    let m = vpm::Manifest::from_dir(dir).unwrap();
    let target = format!("{url}/api/v1/{}/{}", m.package.name, m.package.version);
    velt_http::fetch("PUT", &target, &headers, &body).unwrap()
}

#[test]
fn owners_yank_and_search() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("server");
    let (server, alice) = start(&root, Some("alice"));
    let bob = auth::add_user(&root, "bob").unwrap();
    let url = format!("http://{}", server.addr());
    let loc = client(&tmp.path().join("home"), &url);

    // alice publishes `json` and owns it; bob can't publish it.
    let lib = tmp.path().join("json");
    package(
        &lib,
        "json",
        "1.0.0",
        "description: \"JSON for Velt\", keywords: [\"parser\"]",
    );
    let publish = |token: &str| upload(&url, &lib, token);
    assert_eq!(publish(&alice).status, 201);
    assert_eq!(call("GET", &url, "json/owners", "").body_text(), "alice\n");
    package(&lib, "json", "1.1.0", "");
    let denied = publish(&bob);
    assert_eq!(denied.status, 403, "{}", denied.body_text());
    assert!(denied
        .body_text()
        .contains("`bob` is not an owner of `json`"));

    // Owners: only owners change them; users must exist; the last one stays.
    assert_eq!(call("PUT", &url, "json/owners/bob", &bob).status, 403);
    assert_eq!(call("PUT", &url, "json/owners/carol", &alice).status, 404);
    assert_eq!(call("PUT", &url, "json/owners/bob", &alice).status, 200);
    assert_eq!(publish(&bob).status, 201);
    assert_eq!(call("DELETE", &url, "json/owners/alice", &bob).status, 200);
    assert_eq!(call("DELETE", &url, "json/owners/bob", &bob).status, 409);
    assert_eq!(call("GET", &url, "json/owners", "").body_text(), "bob\n");
    assert_eq!(call("GET", &url, "nope/owners", "").status, 404);

    // Yank: owners only; the index records it and search skips it.
    assert_eq!(call("PUT", &url, "json/1.1.0/yank", &alice).status, 403);
    assert_eq!(call("PUT", &url, "json/1.1.0/yank", "").status, 401);
    assert_eq!(call("PUT", &url, "json/1.1.0/yank", &bob).status, 200);
    assert_eq!(call("PUT", &url, "json/9.9.9/yank", &bob).status, 404);
    let index = vpm::registry::read_index(&loc, "json").unwrap().unwrap();
    assert_eq!(
        index
            .versions
            .iter()
            .map(|v| (v.version.as_str(), v.yanked))
            .collect::<Vec<_>>(),
        [("1.0.0", false), ("1.1.0", true)]
    );
    // The server takes the description and keywords from the uploaded package.velt, per
    // version; search shows the newest version's (1.1.0 is yanked, so 1.0.0's).
    assert_eq!(
        index.versions[0].description.as_deref(),
        Some("JSON for Velt")
    );
    assert_eq!(index.versions[1].description, None);
    let hits = vpm::search::search(&loc, "JS").unwrap();
    assert_eq!(
        hits,
        [vpm::search::Hit {
            name: "json".into(),
            version: "1.0.0".into(),
            description: Some("JSON for Velt".into()),
            keywords: vec!["parser".into()],
        }]
    );
    assert_eq!(vpm::search::search(&loc, "parser").unwrap().len(), 1);
    assert!(vpm::search::search(&loc, "http").unwrap().is_empty());
    assert_eq!(call("DELETE", &url, "json/1.1.0/yank", &bob).status, 200);
    let hit = &vpm::search::search(&loc, "json").unwrap()[0];
    assert_eq!(
        (hit.version.as_str(), hit.description.as_deref()),
        ("1.1.0", None)
    );
    server.stop();
}

#[test]
fn an_open_registry_has_no_owners() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("server");
    let (server, _) = start(&root, None);
    let url = format!("http://{}", server.addr());
    let loc = client(&tmp.path().join("home"), &url);
    let lib = tmp.path().join("lib");
    package(&lib, "lib", "1.0.0", "");
    vpm::registry::publish(&lib, &loc).unwrap();
    vpm::yank::yank(&loc, "lib", "1.0.0", true).unwrap();
    assert_eq!(call("GET", &url, "lib/owners", "").body_text(), "");
    let refused = call("PUT", &url, "lib/owners/alice", "");
    assert_eq!(refused.status, 400);
    assert!(refused.body_text().contains("has no users"));

    // Once the registry has users, nobody may take over the unowned package...
    let alice = auth::add_user(&root, "alice").unwrap();
    assert_eq!(call("DELETE", &url, "lib/1.0.0/yank", "").status, 401);
    let taken = call("PUT", &url, "lib/owners/alice", &alice);
    assert_eq!(taken.status, 403);
    assert!(
        taken.body_text().contains("velt registry owner add"),
        "{}",
        taken.body_text()
    );
    assert_eq!(call("DELETE", &url, "lib/1.0.0/yank", &alice).status, 403);
    package(&lib, "lib", "1.1.0", "");
    assert_eq!(upload(&url, &lib, &alice).status, 403);
    // ...until an administrator assigns an owner; a new package is still claimed by its first
    // publisher.
    owners::set_by_admin(&root, "lib", "alice", true).unwrap();
    assert_eq!(call("DELETE", &url, "lib/1.0.0/yank", &alice).status, 200);
    assert_eq!(upload(&url, &lib, &alice).status, 201);
    let fresh = tmp.path().join("fresh");
    package(&fresh, "fresh", "1.0.0", "");
    assert_eq!(upload(&url, &fresh, &alice).status, 201);
    assert_eq!(call("GET", &url, "fresh/owners", "").body_text(), "alice\n");
    // The administrator may remove the last owner (and assign another).
    assert!(owners::set_by_admin(&root, "lib", "alice", false)
        .unwrap()
        .is_empty());
    assert!(owners::set_by_admin(&root, "lib", "nobody", true).is_err());
    assert!(owners::set_by_admin(&root, "nope", "alice", true).is_err());
    assert!(owners::set_by_admin(&root, "..", "alice", true).is_err());
    server.stop();
}

mod access;
mod uploads;
