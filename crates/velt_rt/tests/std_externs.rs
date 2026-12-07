//! Every `declare function` in `std/**/*.velt` must match the runtime's definition exactly, as the
//! compiler lowers it: WebAssembly links only identical signatures, so a mismatch native builds
//! tolerate (an ignored `i32` result, a `u64` where a pointer is 64 bits wide) breaks wasm32.
//!
//! The Velt side is mapped with the lowering ABI of `declare function` (rt_abi_async.md §3.1):
//! scalars stay scalars, every other value (string, array, struct, tuple, closure, `Promise`) is a
//! pointer, and an aggregate result becomes a trailing out-pointer with a `void` return. The Rust
//! side is read from the `#[no_mangle] extern "C"` definitions in velt_rt (also what velt_rt_host
//! hosts) and in velt_rt_wasm's own modules. `bool` and `u8` are the same type at this boundary.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// An ABI-level type: the width class the linker (and wasm's validator) sees.
type Sig = (Vec<String>, String);

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, ext, out);
        } else if path.extension().is_some_and(|e| e == ext) {
            out.push(path);
        }
    }
}

/// Splits `a, b<c, d>, [e, f]` at top-level commas.
fn split_top(list: &str) -> Vec<String> {
    let (mut out, mut depth, mut cur) = (vec![], 0i32, String::new());
    for c in list.chars() {
        match c {
            '<' | '(' | '[' | '{' => depth += 1,
            '>' | ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    out.push(cur);
    out.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Index of the `)` that closes the `(` at `open`.
fn closing_paren(text: &str, open: usize) -> usize {
    let mut depth = 0;
    for (i, c) in text[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return open + i;
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced parentheses in {}", &text[open..]);
}

/// The ABI class of a Velt type in an extern signature.
fn velt_class(ty: &str) -> String {
    let ty = ty.trim();
    match ty {
        "i8" | "i16" | "i32" | "i64" | "u16" | "u32" | "u64" | "f32" | "f64" => ty.to_string(),
        "bool" | "u8" => "u8".to_string(),
        "number" => "f64".to_string(),
        // The address of a symbol record (rt_abi.md "Symbols").
        "symbol" => "ptr".to_string(),
        "" | "void" | "never" => "void".to_string(),
        // A C pointer, null or not, is one scalar pointer.
        t if t.starts_with("Ptr<") => "ptr".to_string(),
        _ => "agg".to_string(),
    }
}

/// `symbol -> (params, result)` of every `declare function` under `std/` (not `declare c`,
/// `declare host` and the compiler's own). A symbol several files declare keeps one of them.
fn velt_declarations() -> BTreeMap<String, (Sig, PathBuf)> {
    velt_declaration_list()
        .into_iter()
        .map(|(name, sig, path)| (name, (sig, path)))
        .collect()
}

/// Every `declare function` under `std/` as in `velt_declarations`, one entry per declaring file.
fn velt_declaration_list() -> Vec<(String, Sig, PathBuf)> {
    let mut paths = vec![];
    files(&repo().join("std"), "velt", &mut paths);
    let mut out = vec![];
    for path in paths {
        let text = std::fs::read_to_string(&path).expect("read std source");
        let mut rest = text.as_str();
        while let Some(i) = rest.find("declare ") {
            let line_start = rest[..i].rfind('\n').map_or(0, |n| n + 1);
            // `export declare …`: a module's bindings file (`rt.velt`) shares them with the
            // module's other files.
            let lead = rest[line_start..i].trim();
            if !lead.is_empty() && lead != "export" {
                // Prose (a comment) mentioning `declare`, not a declaration.
                rest = &rest[i + "declare ".len()..];
                continue;
            }
            // The line before: `@intrinsic` (std/lang/intrinsics) makes the declaration the
            // compiler's, not the runtime's (std writes a decorator on a line of its own).
            let before = rest[..line_start].trim_end();
            let decorated = before[before.rfind('\n').map_or(0, |n| n + 1)..].starts_with('@');
            let decl = &rest[i..];
            let end = decl.find(';').expect("declaration ends with `;`");
            rest = &decl[end..];
            let decl = &decl[..end];
            if decorated && decl.starts_with("declare ") {
                continue;
            }
            // An intrinsic and a decorator are the compiler's
            // (std/lang/intrinsics), a generated function's body is a source generator's and a
            // host function is the JS host's (a WebAssembly import, rt_abi.md "Host values"), and
            // a C function or C type a C library's (docs/internals/design/c-ffi.md).
            if [
                "declare decorator ",
                "declare generated(",
                "declare host(",
                "declare c(",
                "declare c type ",
            ]
            .iter()
            .any(|kw| decl.starts_with(kw))
            {
                continue;
            }
            let Some(f) = decl.find("function ") else {
                continue;
            };
            let open = decl.find('(').expect("parameter list");
            let name = decl[f + "function ".len()..open].trim().to_string();
            let close = closing_paren(decl, open);
            let ret = decl[close + 1..].trim().trim_start_matches(':').trim();
            let mut params: Vec<String> = split_top(&decl[open + 1..close])
                .iter()
                .map(|p| velt_class(p.split_once(':').map_or("", |(_, t)| t)))
                .map(|c| if c == "agg" { "ptr".to_string() } else { c })
                .collect();
            let ret = match velt_class(ret).as_str() {
                "agg" if decl.contains("async ") => "ptr".to_string(),
                "agg" => {
                    params.push("ptr".to_string());
                    "void".to_string()
                }
                c => c.to_string(),
            };
            out.push((name, (params, ret), path.clone()));
        }
    }
    out
}

/// `pub type NAME = TYPE;` aliases in both runtimes' sources.
fn type_aliases() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for path in runtime_sources("velt_rt")
        .into_iter()
        .chain(runtime_sources("velt_rt_wasm"))
    {
        let text = std::fs::read_to_string(&path).expect("read runtime source");
        for line in text.lines().map(str::trim) {
            let Some(rest) = line.strip_prefix("pub type ") else {
                continue;
            };
            if let Some((name, ty)) = rest.trim_end_matches(';').split_once(" = ") {
                out.insert(name.trim().to_string(), ty.trim().to_string());
            }
        }
    }
    out
}

/// The ABI class of a Rust type in an `extern "C"` signature.
fn rust_class(ty: &str, aliases: &BTreeMap<String, String>) -> String {
    let mut ty = ty.trim();
    while let Some(target) = aliases.get(ty) {
        ty = target;
    }
    if ty.starts_with("Handle<") {
        // `handle::Handle<T>` is `repr(transparent)` over `u64`.
        return "u64".to_string();
    }
    if ty.starts_with('*')
        || ty.starts_with('&')
        || ty.starts_with("Option<")
        || ty.starts_with("extern ")
        || ty.starts_with("unsafe extern ")
    {
        return "ptr".to_string();
    }
    match ty {
        "" | "()" | "!" => "void".to_string(),
        "bool" | "u8" => "u8".to_string(),
        "usize" | "isize" => format!("{ty} (use u64/i64 or a pointer)"),
        // Callbacks named by an alias are function pointers.
        _ if ty.ends_with("Fn") => "ptr".to_string(),
        _ => ty.to_string(),
    }
}

/// `symbol -> signatures` of the `#[no_mangle] extern "C"` functions in the given sources (a
/// symbol can have several cfg-gated definitions).
fn rust_definitions(paths: &[PathBuf]) -> BTreeMap<String, Vec<(Sig, PathBuf)>> {
    let aliases = type_aliases();
    let mut out: BTreeMap<String, Vec<(Sig, PathBuf)>> = BTreeMap::new();
    for path in paths {
        let text = std::fs::read_to_string(path).expect("read runtime source");
        let mut rest = text.as_str();
        while let Some(i) = rest.find("#[no_mangle]") {
            let item = &rest[i..];
            rest = &item["#[no_mangle]".len()..];
            // `C-unwind`: the functions a Velt panic unwinds through (src/panic.rs).
            let Some((f, kw)) = ["extern \"C\" fn ", "extern \"C-unwind\" fn "]
                .into_iter()
                .filter_map(|kw| item.find(kw).map(|f| (f, kw)))
                .min()
            else {
                continue;
            };
            let open = f + item[f..].find('(').expect("parameter list");
            let name = item[f + kw.len()..open].trim().to_string();
            let close = closing_paren(item, open);
            let body = close + item[close..].find('{').expect("function body");
            let ret = item[close + 1..body].trim().trim_start_matches("->");
            let params = split_top(&item[open + 1..close])
                .iter()
                .map(|p| rust_class(p.split_once(':').map_or("", |(_, t)| t), &aliases))
                .collect();
            let sig = (params, rust_class(ret, &aliases));
            out.entry(name).or_default().push((sig, path.clone()));
        }
    }
    out
}

fn runtime_sources(krate: &str) -> Vec<PathBuf> {
    let mut paths = vec![];
    files(
        &repo().join("crates").join(krate).join("src"),
        "rs",
        &mut paths,
    );
    paths
}

/// `path` relative to the repository root, for messages.
fn short(path: &Path) -> String {
    let root = repo().canonicalize().expect("repository root");
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    path.strip_prefix(&root)
        .unwrap_or(&path)
        .display()
        .to_string()
}

fn render((params, ret): &Sig) -> String {
    format!("({}) -> {ret}", params.join(", "))
}

/// Mismatches between the std declarations and one runtime's definitions.
fn mismatches(defs: &BTreeMap<String, Vec<(Sig, PathBuf)>>, required: bool) -> Vec<String> {
    let mut out = vec![];
    for (name, (want, velt_path)) in velt_declarations() {
        // The SIMD operations and the math operations (`velt_math_*`, and `velt_rt_math_*`, which
        // keep the names they had in velt_rt) are emitted inline by the backends (rt_abi.md
        // "SIMD", "Math operations"): no runtime defines them. `velt_vir`'s
        // `simd` tests and the verifier (math) check their declarations. The `velt_eh_*` family
        // (`velt_eh_try`, `velt_eh_catches`, `velt_eh_personality`) is defined by the backend in
        // each object (docs/internals/design/unwinding.md), never by a runtime. velt/arch's
        // instructions (`velt_arch_*`) are LLVM's too, one per row of `velt_vir::arch`'s table,
        // whose tests check the declarations. The field operations (`velt_field_*`, rt_abi.md
        // "Field arithmetic") are inline as well; the verifier checks them against
        // `velt_vir::field`. WebAssembly's instructions (`velt_wasm_*`, rt_abi.md "WebAssembly's
        // instructions") are LLVM's on that target, checked by the verifier against
        // `velt_vir::wasm`.
        if name.starts_with("velt_simd_")
            || name.starts_with("velt_wasm_")
            || name.starts_with("velt_field_")
            || name.starts_with("velt_arch_")
            || name.starts_with("velt_math_")
            || name.starts_with("velt_rt_math_")
            || name.starts_with("velt_eh_")
        {
            continue;
        }
        let Some(found) = defs.get(&name) else {
            if required {
                out.push(format!(
                    "{name}: declared in {}, not defined",
                    short(&velt_path)
                ));
            }
            continue;
        };
        for (got, rust_path) in found {
            if *got != want {
                out.push(format!(
                    "{name}: std {} ({}) vs runtime {} ({})",
                    render(&want),
                    short(&velt_path),
                    render(got),
                    short(rust_path)
                ));
            }
        }
    }
    out
}

/// The std files whose declarations velt_rt may lack, bindings WebAssembly builds use:
/// std/fs/rt_sync.velt (the calls of `#fs-rt`'s WebAssembly variant: velt_rt_wasm's alone, a
/// native build uses rt_sched.velt), std/process/tty_wasm.velt (`#tty`'s default variant: native
/// builds ask the OS from std), std/host/rt.velt (`#host-rt`'s default variant: a native program
/// has no JS host, std/host/rt_native.velt), std/lang/hooks/out_rt.velt (`#stdout-sys`' default
/// variant: native builds write stdout and stderr from std, out_hooked.velt),
/// std/lang/hooks/thrown_at_wasm.velt (`#thrown-at`'s: native builds keep the last throw's
/// location in std, thrown_at_native.velt), and the JS host's executor files,
/// std/lang/hooks/os_js.velt (`#sched-os`' JS host variant, which writes a debug view's line
/// through the runtime's stderr, as out_rt.velt does) and
/// std/lang/hooks/sched_host.velt (the turns the host drives, which flush the runtime's output
/// before they hand back to the host) (#2196).
const WASM_ONLY_BINDINGS: &[&str] = &[
    "std/fs/rt_sync.velt",
    "std/host/rt.velt",
    "std/lang/hooks/out_rt.velt",
    "std/lang/hooks/os_js.velt",
    "std/lang/hooks/sched_host.velt",
    "std/process/tty_wasm.velt",
    "std/lang/hooks/thrown_at_wasm.velt",
];

/// The externs std declares that only the executor in Velt serves, and no runtime defines (velt_rt's
/// went with #2196 9d and the Node timer order, velt_rt_wasm's with its executor, #3905): they
/// are in velt_common `std_hooks::SCHED_EXTERNS`, so lowering calls a hook of the executor in
/// place of every call of their `declare function`, on every target (velt_vir `lower/sched.rs`),
/// and no call reaches the linker. `executor_only_externs_are_lowered_as_hooks` checks both.
const EXECUTOR_ONLY: &[&str] = &[
    "velt_rt_task_id",
    "velt_rt_uncaught_now",
    "velt_rt_microtask",
    "velt_rt_timer_new",
    "velt_rt_timer_turn",
    "velt_rt_timer_again",
    "velt_rt_timer_clear",
    "velt_rt_timer_free",
    // The process lifetime's, since velt_rt's went (#2196).
    "velt_rt_keep_alive_acquire",
    "velt_rt_keep_alive_release",
    "velt_rt_timer_unref_due",
    // `new Promise`'s and the async generator queue's latches, since velt_rt's went (#2196).
    "velt_rt_latch_new",
    "velt_rt_latch_free",
    "velt_rt_latch_open",
    "velt_rt_latch_wait",
];

/// Whether `name`, declared in `paths` and not defined by velt_rt, is a WebAssembly-only leaf:
/// declared in files of `WASM_ONLY_BINDINGS` and nowhere else, and defined by velt_rt_wasm (whose check
/// below verifies its signature). A declaration velt_rt lacks in any other std file is a
/// mistake, even when velt_rt_wasm has it.
fn wasm_only_leaf(
    name: &str,
    paths: &[PathBuf],
    wasm: &BTreeMap<String, Vec<(Sig, PathBuf)>>,
) -> bool {
    let bindings: Vec<PathBuf> = WASM_ONLY_BINDINGS
        .iter()
        .filter_map(|f| repo().join(f).canonicalize().ok())
        .collect();
    let in_bindings = |p: &PathBuf| p.canonicalize().is_ok_and(|p| bindings.contains(&p));
    !paths.is_empty() && paths.iter().all(in_bindings) && wasm.contains_key(name)
}

#[test]
fn std_declarations_match_velt_rt() {
    let defs = rust_definitions(&runtime_sources("velt_rt"));
    let wasm = rust_definitions(&runtime_sources("velt_rt_wasm"));
    let mut declared_in: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for (name, _, path) in velt_declaration_list() {
        declared_in.entry(name).or_default().push(path);
    }
    let bad: Vec<String> = mismatches(&defs, true)
        .into_iter()
        .filter(|m| {
            let name = m.split_once(':').map_or("", |(n, _)| n);
            let paths = declared_in.get(name).map_or(&[][..], Vec::as_slice);
            let wasm_only = wasm_only_leaf(name, paths, &wasm) || EXECUTOR_ONLY.contains(&name);
            !(m.ends_with(", not defined") && wasm_only)
        })
        .collect();
    assert!(
        bad.is_empty(),
        "{} mismatches:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// The exemption covers the files of `WASM_ONLY_BINDINGS` only, one or several of them: the same
/// name declared in another std file (a native-only file declaring what velt_rt removed), alone or
/// besides them, is not exempt, nor is a name velt_rt_wasm doesn't define.
#[test]
fn only_the_wasm_bindings_may_declare_what_velt_rt_lacks() {
    let wasm = rust_definitions(&runtime_sources("velt_rt_wasm"));
    let name = "velt_rt_fs_read_file_bytes_sync";
    assert!(wasm.contains_key(name), "velt_rt_wasm defines {name}");
    let bindings = repo().join(WASM_ONLY_BINDINGS[0]);
    let other = repo().join("std/process/rt.velt");
    assert!(wasm_only_leaf(name, std::slice::from_ref(&bindings), &wasm));
    assert!(!wasm_only_leaf(name, std::slice::from_ref(&other), &wasm));
    assert!(!wasm_only_leaf(
        name,
        &[bindings.clone(), other.clone()],
        &wasm
    ));
    assert!(!wasm_only_leaf(name, &[], &wasm));
    assert!(!wasm_only_leaf("velt_rt_no_such_leaf", &[bindings], &wasm));
    let tty = repo().join("std/process/tty_wasm.velt");
    assert!(WASM_ONLY_BINDINGS.contains(&"std/process/tty_wasm.velt"));
    assert!(wasm_only_leaf(
        "velt_rt_isatty",
        std::slice::from_ref(&tty),
        &wasm
    ));
    // Declared in two of the bindings files (stdout's and the JS host's executor core).
    let out = repo().join("std/lang/hooks/out_rt.velt");
    let os_js = repo().join("std/lang/hooks/os_js.velt");
    let both = [out, os_js];
    assert!(wasm_only_leaf("velt_rt_write_byte", &both, &wasm));
    let with_other = [both[0].clone(), both[1].clone(), other.clone()];
    assert!(!wasm_only_leaf("velt_rt_write_byte", &with_other, &wasm));
    assert!(!wasm_only_leaf("velt_rt_isatty", &[tty, other], &wasm));
}

/// `EXECUTOR_ONLY`'s exemption holds because lowering replaces every call of those externs: each
/// is in velt_common's `SCHED_EXTERNS` (read as text: this crate doesn't depend on velt_common;
/// an entry is a string literal or a `&str` constant of that file, as `SCHED_UNREF_DUE`), and std
/// binds none of them with `declare c`, a direct C call lowering keeps, which would link to
/// nothing.
#[test]
fn executor_only_externs_are_lowered_as_hooks() {
    let table =
        std::fs::read_to_string(repo().join("crates/velt_common/src/std_hooks/scheduler.rs"))
            .expect("velt_common's scheduler table");
    let start = table
        .find("pub const SCHED_EXTERNS")
        .expect("SCHED_EXTERNS");
    let list = &table[start..start + table[start..].find("];").expect("its end")];
    let entries: Vec<String> = (list.lines().skip(1))
        .map(|l| l.trim().trim_end_matches(','))
        .filter(|e| !e.is_empty())
        .map(|e| match e.strip_prefix('"') {
            Some(lit) => lit.trim_end_matches('"').to_string(),
            None => {
                let def = format!("pub const {e}: &str = \"");
                let at = table.find(&def).unwrap_or_else(|| panic!("constant {e}")) + def.len();
                table[at..at + table[at..].find('"').expect("its end")].to_string()
            }
        })
        .collect();
    for name in EXECUTOR_ONLY {
        assert!(
            entries.iter().any(|e| e == name),
            "{name} is not in velt_common's SCHED_EXTERNS: lowering would call it, and no runtime \
             defines it"
        );
    }
    let mut sources = vec![];
    files(&repo().join("std"), "velt", &mut sources);
    let mut direct = vec![];
    for path in sources {
        let text = std::fs::read_to_string(&path).expect("std source");
        for line in text.lines().filter(|l| l.contains("declare c(")) {
            for name in EXECUTOR_ONLY {
                if line.contains(&format!("function {name}(")) {
                    direct.push(format!("{}: {name}", short(&path)));
                }
            }
        }
    }
    assert!(
        direct.is_empty(),
        "`declare c` bindings of externs no runtime defines: {direct:?}"
    );
}

/// velt_rt_wasm compiles velt_rt's portable modules from their sources (checked above) and
/// defines the rest itself; symbols it leaves out are not linkable on wasm at all.
#[test]
fn std_declarations_match_velt_rt_wasm() {
    let own: Vec<PathBuf> = runtime_sources("velt_rt_wasm");
    let defs = rust_definitions(&own);
    let bad = mismatches(&defs, false);
    assert!(
        bad.is_empty(),
        "{} mismatches:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// The velt_rt sources velt_rt_wasm compiles through `#[path = "…"]` (a mirrored `mod.rs`
/// brings its whole directory).
fn mirrored_sources() -> Vec<PathBuf> {
    let mut out = vec![];
    for own in runtime_sources("velt_rt_wasm") {
        let text = std::fs::read_to_string(&own).expect("read runtime source");
        let dir = own.parent().expect("source directory");
        for line in text.lines() {
            let Some(rel) = line
                .trim()
                .strip_prefix("#[path = \"")
                .and_then(|r| r.strip_suffix("\"]"))
            else {
                continue;
            };
            let path = dir
                .join(rel)
                .canonicalize()
                .expect("mirrored source exists");
            if path.file_name().is_some_and(|n| n == "mod.rs") {
                files(path.parent().expect("module directory"), "rs", &mut out);
            } else {
                out.push(path);
            }
        }
    }
    out
}

/// A velt_rt directory velt_rt_wasm mirrors part of (`json/`, `fs/`) is portable code: every
/// symbol std declares from a file there must be linkable on wasm too, mirrored or defined by
/// velt_rt_wasm itself (a missing symbol fails only when a wasm program calls it).
#[test]
fn velt_rt_wasm_defines_what_mirrored_directories_export() {
    let mirrored = mirrored_sources();
    let mut wasm_sources = runtime_sources("velt_rt_wasm");
    wasm_sources.extend(mirrored.iter().cloned());
    let wasm = rust_definitions(&wasm_sources);
    let src = repo()
        .join("crates/velt_rt/src")
        .canonicalize()
        .expect("velt_rt sources");
    let dirs: Vec<PathBuf> = mirrored
        .iter()
        .filter_map(|p| p.parent().map(Path::to_path_buf))
        .filter(|d| *d != src)
        .collect();
    let decls = velt_declarations();
    let native = rust_definitions(&runtime_sources("velt_rt"));
    let mut missing = vec![];
    for (name, defs) in &native {
        if !decls.contains_key(name) || wasm.contains_key(name) {
            continue;
        }
        for (_, path) in defs {
            let path = path.canonicalize().unwrap_or_else(|_| path.clone());
            if path.parent().is_some_and(|d| dirs.iter().any(|m| *m == d)) {
                missing.push(format!("{name}: defined in {}", short(&path)));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "not linkable on wasm (mirror the file in velt_rt_wasm):
{}",
        missing.join(
            "
"
        )
    );
}

#[test]
fn the_parsers_see_the_whole_abi() {
    let decls = velt_declarations();
    assert!(decls.len() > 50, "found only {} declarations", decls.len());
    // An async declaration returns its future's pointer; a string result is written through an
    // out pointer after the arguments.
    let (params, ret) = &decls["velt_rt_latch_wait"].0;
    assert_eq!(
        (params.as_slice(), ret.as_str()),
        (&["u64".to_string()][..], "ptr")
    );
    let (params, ret) = &decls["velt_rt_str_own"].0;
    assert_eq!(
        (params.as_slice(), ret.as_str()),
        (&["ptr".to_string(), "ptr".to_string()][..], "void")
    );
    // A floor that shows the parser reads the sources, not the size of the ABI: velt_rt shrinks
    // as std takes its functions over (#2196, #2563): 199 when this was written, 148 on
    // 2026-11-28, 49 with the stdout writer in std, 30 with join and the quoting in containers,
    // fewer again with the table of live views in std.
    // Lower it again when the runtime crosses it; it must stay above what a parser that misreads
    // the files would find (none or a handful).
    let defs = rust_definitions(&runtime_sources("velt_rt"));
    assert!(defs.len() > 15, "found only {} definitions", defs.len());
}
