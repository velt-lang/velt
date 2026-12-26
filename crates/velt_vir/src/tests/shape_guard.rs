//! Shape sharing (docs/internals/design/shape-sharing.md, "How the questions are enforced"):
//! lowering code outside `boxing/` and `shape/` reads a counted-types set of types only through
//! `Cx::ph_rep`, so a type built from a placeholder is answered for its representative and
//! checked at the end of the pass, never silently as "not in the set". Sets of class
//! hierarchies and interfaces (by `DefId`) and of member names need no mapping.

/// The sets keyed by `DefId` or by a member's name: no placeholder can be in one.
const NOT_BY_TYPE: &[&str] = &[
    "roots",
    "recursive",
    "weak_roots",
    "lock_roots",
    "proxy_roots",
    "any_held",
    "dyn_to_any",
    "any_call_keys",
];

/// `path`'s reads of a counted-types set of types that don't map placeholders first.
fn unguarded(path: &std::path::Path, out: &mut Vec<String>) {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    for (i, line) in text.lines().enumerate() {
        let mut rest = line;
        while let Some(at) = rest.find("boxing.") {
            rest = &rest[at + "boxing.".len()..];
            let set: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            let after = &rest[set.len()..];
            if after.starts_with(".contains(")
                && !NOT_BY_TYPE.contains(&set.as_str())
                && !line.contains("ph_rep(")
            {
                out.push(format!("{}:{}: {}", path.display(), i + 1, line.trim()));
            }
        }
    }
}

fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.is_dir() {
            if name != "boxing" && name != "shape" {
                walk(&p, out);
            }
        } else if name.ends_with(".rs") {
            unguarded(&p, out);
        }
    }
}

#[test]
fn counted_type_sets_are_read_through_the_representative() {
    let lower = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lower");
    let mut found = vec![];
    walk(&lower, &mut found);
    assert!(
        found.is_empty(),
        "counted-types sets read without `ph_rep` (shape sharing would answer them silently \
         for a placeholder):\n{}",
        found.join("\n")
    );
}

#[test]
fn the_guard_finds_an_unguarded_read() {
    let dir = std::env::temp_dir().join(format!("velt-shape-guard-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("probe.rs");
    std::fs::write(
        &f,
        "let b = self.boxing.array_views.contains(&t);\nlet c = self.boxing.roots.contains(&d);\n",
    )
    .unwrap();
    let mut found = vec![];
    unguarded(&f, &mut found);
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(found.len(), 1, "{found:?}");
}

/// The reads of a type's kind straight from the type table (`types.kind`) that may see a
/// placeholder and handle it themselves: `Cx::kind` (an ICE), `mentions_params`, the shape
/// questions mapping through `ph_rep`, and the spelling of a type (a placeholder's name). Every other
/// read goes through `Cx::raw_kind`, an ICE on a placeholder.
const RAW_KIND_READS: &[(&str, &str)] = &[
    ("types.rs", "        match self.types.kind(t) {"),
    // The shape questions of type_kinds.rs (split out of types.rs), through `ph_rep`.
    (
        "type_kinds.rs",
        "        match self.types.kind(self.ph_rep(t)) {",
    ),
    (
        "type_kinds.rs",
        "        matches!(self.types.kind(t), TyKind::Ptr(_))",
    ),
    ("type_kinds.rs", "                self.types.kind(t),"),
    // `mentions_params`.
    (
        "type_kinds.rs",
        "        let found = match self.types.kind(t) {",
    ),
    ("type_spelling.rs", "        let kind = cx.types.kind(t);"),
];

fn raw_reads(dir: &std::path::Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if p.is_dir() {
            // can_throw/ reads the types of checked bodies, before any code has a placeholder.
            if name != "shape" && name != "can_throw" {
                raw_reads(&p, out);
            }
            continue;
        }
        if !name.ends_with(".rs") {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        for (i, line) in text.lines().enumerate() {
            let allowed = RAW_KIND_READS.iter().any(|(f, l)| name == *f && line == *l);
            // `hir.types` is the HIR's table, which never holds a placeholder.
            let lowering = line.contains("self.types.kind(") || line.contains("cx.types.kind(");
            if lowering && !allowed {
                out.push(format!("{}:{}: {}", p.display(), i + 1, line.trim()));
            }
        }
    }
}

#[test]
fn kinds_are_read_through_raw_kind() {
    let lower = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lower");
    let mut found = vec![];
    raw_reads(&lower, &mut found);
    assert!(
        found.is_empty(),
        "a type's kind read straight from the type table (use `Cx::raw_kind`, which ICEs on a \
         placeholder, or a shape question):\n{}",
        found.join("\n")
    );
}
