use super::*;

const FULL: &str = r#"
import type { Package } from "velt/package";

export const pkg: Package = {
  name: "hello",
  version: "0.1.0",
  entry: "src/app.velt",
  registry: "https://registry.example.com",
  dependencies: { json: "1.2", "my-util": { path: "../util" }, http: { version: "0.3" } },
  paths: { "@app/*": "src/*" },
  jsx: { importSource: "sigx" },
  native: { targets: ["x86_64-unknown-linux-gnu"], c: { x: { sources: ["native/x.c"], unchecked: true, threads: 2 } } },
  nativeThreads: { x: 3 },
  build: { cpu: "x86-64-v3", wasm: { threads: true } },
};
"#;

#[test]
fn to_velt_round_trips_and_is_formatted() {
    let m = Manifest::parse(FULL).unwrap();
    let text = m.to_velt();
    assert!(
        text.starts_with("import type { Package } from \"velt/package\";\n"),
        "{text}"
    );
    assert!(
        text.contains("\"my-util\": { path: \"../util\" }"),
        "{text}"
    );
    assert_eq!(Manifest::parse(&text).unwrap(), m);
    assert_eq!(velt_fmt::format_source(&text).unwrap(), text);
    assert_eq!(m.build.and_then(|b| b.cpu).as_deref(), Some("x86-64-v3"));

    // Defaults are left out.
    let minimal =
        Manifest::parse("export const pkg: Package = { name: \"a\", version: \"1.0.0\" };")
            .unwrap()
            .to_velt();
    assert_eq!(
        minimal,
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"a\", version: \"1.0.0\" };\n"
    );
}

#[test]
fn build_cpu_must_be_a_cpu_name() {
    let parse = |build: &str| {
        Manifest::parse(&format!(
            "export const pkg: Package = {{ name: \"a\", version: \"1.0.0\", build: {build} }};"
        ))
    };
    assert!(parse("{ cpu: \"znver4\" }").is_ok());
    let err = parse("{ cpu: \"Zen 4\" }").unwrap_err();
    assert!(err.contains("is not a CPU name"), "{err}");
    assert!(parse("{ arch: \"x\" }").is_err());
}

#[test]
fn build_wasm_threads_is_a_boolean() {
    let text = |build: &str| {
        format!(
            "export const pkg: Package = {{ name: \"a\", version: \"1.0.0\", build: {build} }};"
        )
    };
    for (build, on) in [
        ("{ wasm: { threads: true } }", true),
        ("{ cpu: \"znver4\", wasm: { threads: false } }", false),
        ("{ wasm: {} }", false),
        ("{}", false),
    ] {
        let m = Manifest::parse(&text(build)).unwrap();
        assert_eq!(m.wasm_threads(), on, "{build}");
        assert_eq!(Manifest::parse(&m.to_velt()).unwrap(), m, "{build}");
    }
    for (build, says) in [
        (
            "{ wasm: { threads: 4 } }",
            "`build.wasm.threads` must be a boolean, not a number",
        ),
        (
            "{ wasm: { threads: \"true\" } }",
            "`build.wasm.threads` must be a boolean, not a string",
        ),
        (
            "{ wasm: true }",
            "`build.wasm` must be an object, not a boolean",
        ),
        ("{ wasm: { thread: true } }", "`thread`"),
    ] {
        let e = Manifest::parse(&text(build)).unwrap_err();
        assert!(e.contains(says), "{build}: {e}");
    }
}

#[test]
fn strings_are_escaped() {
    let mut m = Manifest::parse(FULL).unwrap();
    let path = "../a \"b\"\\c\u{1}\n";
    m.dependencies.insert(
        "odd".into(),
        Dependency::Detailed(DetailedDependency {
            version: None,
            path: Some(path.into()),
            ..Default::default()
        }),
    );
    let text = m.to_velt();
    assert_eq!(
        Manifest::parse(&text).unwrap().dependencies["odd"].path(),
        Some(path)
    );
}

#[test]
fn json_has_the_package_shape_with_defaults() {
    let json = Manifest::parse(FULL).unwrap().to_json();
    assert_eq!(json["name"], "hello");
    assert_eq!(json["dependencies"]["json"], "1.2");
    assert_eq!(json["dependencies"]["my-util"]["path"], "../util");
    assert_eq!(json["paths"]["@app/*"], "src/*");
    assert_eq!(json["jsx"]["importSource"], "sigx");
    assert_eq!(json["native"]["targets"][0], "x86_64-unknown-linux-gnu");
    let minimal =
        Manifest::parse("export const pkg: Package = { name: \"a\", version: \"1.0.0\" };")
            .unwrap()
            .to_json();
    assert_eq!(minimal["entry"], DEFAULT_ENTRY);
    assert_eq!(minimal["dependencies"], serde_json::json!({}));
    assert!(minimal.get("native").is_none() && minimal.get("registry").is_none());
}

/// `lint` round-trips through `to_velt`, and the JSON has only the parts that are set.
#[test]
fn lint_levels_round_trip() {
    let src = "export const pkg: Package = { name: \"a\", version: \"1.0.0\", lint: { rules: { \"perf/number-double\": \"off\" } } };";
    let m = Manifest::parse(src).unwrap();
    let lint = m.lint.clone().unwrap();
    assert_eq!(lint.perf, None);
    assert_eq!(lint.rules["perf/number-double"], LintLevel::Off);
    assert_eq!(
        m.to_json()["lint"],
        serde_json::json!({ "rules": { "perf/number-double": "off" } })
    );
    assert_eq!(Manifest::parse(&m.to_velt()).unwrap().lint, Some(lint));
    let err = Manifest::parse("export const pkg: Package = { name: \"a\", version: \"1.0.0\", lint: { perf: \"loud\" } };")
        .unwrap_err();
    assert!(err.contains("`lint.perf` must be"), "{err}");
}

#[test]
fn errors_name_the_file_and_line() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(MANIFEST_FILE);
    std::fs::write(
        &path,
        "export const pkg: Package = {\n  name: \"a\",\n  version: 1,\n};\n",
    )
    .unwrap();
    let err = Manifest::from_path(&path).unwrap_err();
    assert_eq!(
        err,
        format!(
            "{}:3:12: error: `version` must be a string, not a number",
            path.display()
        )
    );
    let err = Manifest::parse("export const pkg: Package = { name: null };").unwrap_err();
    assert!(
        err.starts_with("package.velt:1:37: error: `null` is not allowed"),
        "{err}"
    );
}

#[test]
fn reads_are_bounded_and_utf8() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(MANIFEST_FILE);
    std::fs::write(&path, vec![b' '; read::MAX_BYTES + 1]).unwrap();
    assert!(Manifest::from_path(&path)
        .unwrap_err()
        .ends_with("larger than 64 KiB"));
    std::fs::write(&path, [0xff, 0xfe]).unwrap();
    assert!(Manifest::from_path(&path)
        .unwrap_err()
        .ends_with("not valid UTF-8"));
}

#[test]
fn a_velt_toml_gets_the_converted_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join(LEGACY_MANIFEST_FILE),
        "[package]\nname = \"old\"\nversion = \"1.0.0\"\n[dependencies]\njson = \"1\"\n",
    )
    .unwrap();
    let err = Manifest::from_dir(tmp.path()).unwrap_err();
    assert!(
        err.contains("velt.toml` is no longer read; the manifest is `package.velt`"),
        "{err}"
    );
    let converted = &err[err.find("import type").expect("the converted manifest")..];
    let m = Manifest::parse(converted).unwrap();
    assert_eq!((m.package.name.as_str(), m.dependencies.len()), ("old", 1));

    std::fs::write(tmp.path().join(LEGACY_MANIFEST_FILE), "[package").unwrap();
    let err = Manifest::from_dir(tmp.path()).unwrap_err();
    assert!(err.contains("could not be converted"), "{err}");

    // Once package.velt exists, velt.toml is ignored.
    std::fs::write(
        tmp.path().join(MANIFEST_FILE),
        Manifest::parse(converted).unwrap().to_velt(),
    )
    .unwrap();
    assert!(Manifest::from_dir(tmp.path()).is_ok());
}

#[test]
fn entry_stays_inside_the_package() {
    for entry in [
        "",
        "/etc/passwd",
        "../../x.velt",
        "src/../../x.velt",
        "src\\\\main.velt",
        "C:/x.velt",
        "c:x.velt",
        ".",
        "./",
        "src//main.velt",
    ] {
        let src = format!(
            "export const pkg: Package = {{ name: \"a\", version: \"1.0.0\", entry: \"{entry}\" }};"
        );
        let err = Manifest::parse(&src).unwrap_err();
        assert!(
            err.contains("must be a `/`-separated path to a file inside the package"),
            "{entry}: {err}"
        );
    }
    let ok =
        "export const pkg: Package = { name: \"a\", version: \"1.0.0\", entry: \"./main.velt\" };";
    assert_eq!(Manifest::parse(ok).unwrap().package.entry, "./main.velt");
}

#[test]
fn finds_enclosing_package() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("a/src/deep")).unwrap();
    std::fs::write(tmp.path().join("a/package.velt"), "").unwrap();
    assert_eq!(
        find_package_root(&tmp.path().join("a/src/deep")),
        Some(tmp.path().join("a"))
    );
    assert_eq!(
        find_package_root(&tmp.path().join("a/src/deep/x.velt")),
        Some(tmp.path().join("a"))
    );
    // A package that still has a velt.toml is found, so it can be told to migrate.
    std::fs::create_dir_all(tmp.path().join("b/src")).unwrap();
    std::fs::write(tmp.path().join("b/velt.toml"), "").unwrap();
    assert_eq!(
        find_package_root(&tmp.path().join("b/src")),
        Some(tmp.path().join("b"))
    );
}

/// `std/package/` (`manifest.velt` and `workspace.velt`, which velt/package re-exports: the types
/// editors and `velt doc` show) declares exactly the schema's fields, with the same optionality
/// and types.
#[test]
fn std_package_types_match_the_schema() {
    use velt_syntax::ast::{ItemKind, TypeExprKind};
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std/package");
    let sources: Vec<(String, velt_syntax::ast::Module)> = ["manifest.velt", "workspace.velt"]
        .iter()
        .map(|file| {
            let src = std::fs::read_to_string(dir.join(file)).unwrap();
            let (module, diags) = velt_syntax::parse_file(FileId(0), &src);
            assert!(diags.is_empty(), "{file}: {diags:?}");
            (src, module)
        })
        .collect();
    let declared = |name: &str| -> Vec<String> {
        let (src, alias) = sources
            .iter()
            .find_map(|(src, module)| {
                module.items.iter().find_map(|item| match &item.kind {
                    ItemKind::TypeAlias(a) if a.name.name == name && item.exported => {
                        Some((src, a))
                    }
                    _ => None,
                })
            })
            .unwrap_or_else(|| panic!("std/package/ exports no type `{name}`"));
        let TypeExprKind::Object(fields) = &alias.ty.kind else {
            panic!("`{name}` is not an object type");
        };
        fields
            .iter()
            .map(|f| {
                let text = &src[f.span.lo as usize..f.span.hi as usize];
                text.trim_end_matches(';')
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    };
    let expected = |fields: &[schema::Field]| -> Vec<String> {
        fields
            .iter()
            .map(|f| format!("{}{}: {}", f.key, if f.required { "" } else { "?" }, f.ty))
            .collect()
    };
    for (name, fields) in [
        ("Package", schema::PACKAGE),
        ("DependencySource", schema::DEPENDENCY),
        ("AllowNativeSource", schema::ALLOW_NATIVE),
        ("Jsx", schema::JSX),
        ("Native", schema::NATIVE),
        ("Prebuilt", schema::PREBUILT),
        ("CLibrary", schema::C_LIBRARY),
        ("CPlatform", schema::C_PLATFORM),
        ("Build", schema::BUILD),
        ("Wasm", schema::WASM),
        ("Lint", schema::LINT),
        ("Workspace", schema::WORKSPACE),
    ] {
        assert_eq!(declared(name), expected(fields), "`{name}` in std/package/");
    }
}

#[test]
fn windows_device_names_are_not_package_names() {
    for name in [
        "con", "prn", "aux", "nul", "com0", "com1", "com9", "lpt1", "lpt9",
    ] {
        assert!(is_windows_device_name(name), "{name}");
        assert!(!is_valid_package_name(name), "{name}");
        let err = check_name(name).unwrap_err();
        assert!(err.contains("device name on Windows"), "{err}");
    }
    assert!(is_windows_device_name("CON") && is_windows_device_name("Lpt3"));
    for name in [
        "console",
        "con-utils",
        "null",
        "com",
        "com10",
        "comx",
        "lpt",
        "auxiliary",
    ] {
        assert!(!is_windows_device_name(name), "{name}");
        assert!(is_valid_package_name(name), "{name}");
    }
}

/// `velt/…` (and `std/…`) are the standard library's modules: no package or dependency may be
/// named `velt` or `std`.
#[test]
fn the_standard_library_names_are_reserved() {
    for name in ["velt", "std"] {
        let text =
            format!("export const pkg: Package = {{ name: \"{name}\", version: \"1.0.0\" }};");
        let err = Manifest::parse(&text).unwrap_err();
        assert!(
            err.contains(&format!("`{name}` is reserved for the standard library")),
            "{err}"
        );
        assert!(!is_valid_package_name(name));
        let dep = format!(
            "export const pkg: Package = {{ name: \"a\", version: \"1.0.0\", dependencies: {{ {name}: \"1\" }} }};"
        );
        let err = Manifest::parse(&dep).unwrap_err();
        assert!(
            err.contains(&format!("`{name}` is reserved for the standard library")),
            "{err}"
        );
    }
    // Only the names themselves.
    for name in ["velt-utils", "my-velt", "veltx"] {
        assert!(is_valid_package_name(name), "{name}");
    }
}

#[test]
fn names_once_reserved_for_velts_own_symbols_are_ordinary() {
    // `rt`, `sig` and `native` were reserved for the runtime's `velt_rt_…`, the signature records'
    // `velt_sig_…` and the init functions' `velt_native_…`, which are gone. A package's exports are
    // `velt_<package>__…` (two underscores), so they never meet the compiler's own `velt_<word>_…`
    // names, and the C library's prefixes were ordinary names already.
    for name in [
        "rt",
        "rt-str",
        "rt_str",
        "sig",
        "sig-x",
        "sig_velt",
        "native",
        "native-init",
        "native_x",
        "pthread",
        "sem",
        "shm",
        "posix",
        "runtime",
        "signal",
        "natives",
        "rtx",
    ] {
        assert!(is_valid_package_name(name), "{name}");
        let text =
            format!("export const pkg: Package = {{ name: \"{name}\", version: \"1.0.0\" }};");
        assert!(Manifest::parse(&text).is_ok(), "{name}");
        let dep = format!(
            "export const pkg: Package = {{ name: \"a\", version: \"1.0.0\", dependencies: {{ \"{name}\": \"1\" }} }};"
        );
        assert!(Manifest::parse(&dep).is_ok(), "{name}");
    }
}

#[test]
fn separators_are_single_and_inside_the_name() {
    for name in ["my--pkg", "my__pkg", "my-_pkg", "my_-pkg", "pkg-", "pkg_"] {
        assert!(!is_valid_package_name(name), "{name}");
        let text =
            format!("export const pkg: Package = {{ name: \"{name}\", version: \"1.0.0\" }};");
        let err = Manifest::parse(&text).unwrap_err();
        assert!(
            err.contains("with single `-` or `_` between words"),
            "{err}"
        );
    }
    for name in ["my-pkg", "my_pkg", "a-b_c", "a1-2"] {
        assert!(is_valid_package_name(name), "{name}");
    }
}

#[test]
fn scoped_names_for_packages_and_path_dependencies() {
    let text = r#"export const pkg: Package = {
        name: "@sigx/server-renderer",
        version: "1.0.1",
        dependencies: { "@sigx/reactivity": { path: "../reactivity" }, sigx: { path: "../sigx" } },
    };"#;
    let m = Manifest::parse(text).unwrap();
    assert_eq!(m.package.name, "@sigx/server-renderer");
    assert!(m.dependencies.contains_key("@sigx/reactivity"));
    for name in ["@sigx/reactivity", "@a1/b-c", "@0x/lib", "plain"] {
        assert!(is_valid_dependency_name(name), "{name}");
    }
    for name in [
        "@sigx",
        "@/x",
        "@Sigx/x",
        "@sigx/x/y",
        "@sigx/x--y",
        "@con/x",
        "@a/",
    ] {
        assert!(!is_valid_dependency_name(name), "{name}");
        let text =
            format!("export const pkg: Package = {{ name: \"{name}\", version: \"1.0.0\" }};");
        let err = Manifest::parse(&text).unwrap_err();
        assert!(err.contains("invalid scoped package name"), "{err}");
    }
    // A registry holds scoped packages too: a version is enough.
    let registry = r#"export const pkg: Package = { name: "a", version: "1.0.0", dependencies: { "@sigx/x": "1", "@sigx/y": { version: "^2" } } };"#;
    let m = Manifest::parse(registry).unwrap();
    assert_eq!(m.dependencies["@sigx/x"].version(), Some("1"));
    assert_eq!(m.dependencies["@sigx/y"].version(), Some("^2"));
    // Still not a package name in the unscoped sense (a directory and an export prefix).
    assert!(!is_valid_package_name("@sigx/reactivity"));
}

#[test]
fn define_values_are_literals() {
    let text = r#"export const pkg: Package = {
        name: "a",
        version: "1.0.0",
        define: { __DEV__: "false", __VERSION__: "\"1.0.1\"", LIMIT: "3", RATIO: "0.5", MODE: "'prod'" },
    };"#;
    let m = Manifest::parse(text).unwrap();
    assert_eq!(m.define.len(), 5);
    use velt_syntax::ast::Lit;
    assert_eq!(define_literal("false").unwrap(), Lit::Bool(false));
    assert_eq!(
        define_literal("\"1.0.1\"").unwrap(),
        Lit::Str("1.0.1".into())
    );
    assert_eq!(define_literal("'prod'").unwrap(), Lit::Str("prod".into()));
    assert!(matches!(
        define_literal("3").unwrap(),
        Lit::Int { value, .. } if value.get() == 3
    ));
    assert!(matches!(define_literal("0.5").unwrap(), Lit::Float { .. }));
    for bad in ["1.0.1", "process.env.X", "", "-1", "\"open"] {
        assert!(define_literal(bad).is_err(), "{bad}");
    }
    let bad = r#"export const pkg: Package = { name: "a", version: "1.0.0", define: { "a-b": "1", X: "1.0.1" } };"#;
    let err = Manifest::parse(bad).unwrap_err();
    assert!(
        err.contains("define `a-b`: the name must be an identifier"),
        "{err}"
    );
    assert!(
        err.contains("define `X`: `1.0.1` is not a literal"),
        "{err}"
    );
    // Written back and printed as JSON.
    assert!(m.to_velt().contains("define: {"), "{}", m.to_velt());
}

#[test]
fn a_manifest_with_the_old_name_is_found_and_told_to_rename() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join(OLD_MANIFEST_FILE), "").unwrap();
    let err = Manifest::from_dir(tmp.path()).unwrap_err();
    assert!(err.contains("rename it to `package.velt`"), "{err}");
    assert_eq!(find_package_root(tmp.path()).as_deref(), Some(tmp.path()));
    let renamed = "export const pkg: Package = { name: \"p\", version: \"0.1.0\" };";
    std::fs::write(tmp.path().join(MANIFEST_FILE), renamed).unwrap();
    let read = Manifest::from_dir(tmp.path());
    assert!(read.is_ok(), "{read:?}");
}

/// `private`: a boolean, left out where it is false.
#[test]
fn private_is_a_boolean() {
    let manifest = |value: &str| {
        Manifest::parse(&format!(
            "export const pkg: Package = {{ name: \"a\", version: \"1.0.0\", private: {value} }};"
        ))
    };
    let m = manifest("true").unwrap();
    assert!(m.private);
    assert_eq!(Manifest::parse(&m.to_velt()).unwrap(), m);
    assert!(m.to_json().to_string().contains("\"private\":true"));
    let open = manifest("false").unwrap();
    assert!(!open.private && !open.to_velt().contains("private"));
    let wrong = manifest("\"yes\"").unwrap_err().to_string();
    assert!(
        wrong.contains("`private` must be a boolean, not a string"),
        "{wrong}"
    );
}

/// `registries`: a URL for each root, written back as read.
#[test]
fn registries_are_urls_by_root() {
    let manifest = |field: &str| {
        Manifest::parse(&format!(
            "export const pkg: Package = {{ name: \"a\", version: \"1.0.0\", registries: {field} }};"
        ))
    };
    let m = manifest(r#"{ acme: "https://a.example", velt: "http://127.0.0.1:1" }"#).unwrap();
    assert_eq!(m.registries["acme"], "https://a.example");
    assert_eq!(Manifest::parse(&m.to_velt()).unwrap(), m);
    assert!(m
        .to_json()
        .to_string()
        .contains("\"registries\":{\"acme\":\"https://a.example\""));
    for (bad, why) in [
        (r#"{ "acme/auth": "https://a.example" }"#, "must be a root"),
        (r#"{ std: "https://a.example" }"#, "must be a root"),
        (
            r#"{ "my-corp": "https://a.example", my_corp: "https://b.example" }"#,
            "the same root as `my-corp`",
        ),
        (
            r#"{ acme: "a.example" }"#,
            "must be an http:// or https:// URL",
        ),
        (r#""https://a.example""#, "must be an object"),
    ] {
        let err = manifest(bad).unwrap_err();
        assert!(err.contains(why), "{bad}: {err}");
    }
}

/// A C library's `threads` and the root's `nativeThreads`: whole numbers from 1 to 4096.
#[test]
fn pool_sizes_are_whole_numbers_from_one() {
    let m = Manifest::parse(FULL).unwrap();
    let x = &m.c_libraries.as_ref().unwrap()["x"];
    assert_eq!(x.threads, Some(2));
    assert_eq!(m.native_threads, BTreeMap::from([("x".to_string(), 3)]));
    let json = m.to_json().to_string();
    assert!(json.contains("\"nativeThreads\":{\"x\":3}"), "{json}");
    assert!(json.contains("\"threads\":2"), "{json}");
    for bad in ["0", "4097", "1.5", "\"2\""] {
        let lib = format!(
            "export const pkg: Package = {{ name: \"a\", version: \"1.0.0\", native: {{ c: {{ x: {{ system: {{ default: \"x\" }}, threads: {bad} }} }} }} }};"
        );
        let err = Manifest::parse(&lib).unwrap_err().to_string();
        assert!(
            err.contains("`threads` must be a whole number from 1 to 4096"),
            "{bad}: {err}"
        );
        let root = format!(
            "export const pkg: Package = {{ name: \"a\", version: \"1.0.0\", nativeThreads: {{ x: {bad} }} }};"
        );
        let err = Manifest::parse(&root).unwrap_err().to_string();
        assert!(
            err.contains("`nativeThreads.x` must be a whole number"),
            "{bad}: {err}"
        );
    }
}
