//! Every `declare function` in `std/**/*.velt` is one no runtime has to define: no runtime of
//! Rust code is left (#2196 M5), so a declared extern links to nothing unless the backends emit
//! it inline or lowering replaces every call of it with a hook of the executor in Velt
//! (`std_hooks::SCHED_EXTERNS`).
//!
//! The Velt side is mapped with the lowering ABI of `declare function` (rt_abi_async.md §3.1):
//! scalars stay scalars, every other value (string, array, struct, tuple, closure, `Promise`) is a
//! pointer, and an aggregate result becomes a trailing out-pointer with a `void` return. `bool`
//! and `u8` are the same type at this boundary.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use velt_common::std_hooks::SCHED_EXTERNS;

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

/// `path` relative to the repository root, for messages.
fn short(path: &Path) -> String {
    let root = repo().canonicalize().expect("repository root");
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    path.strip_prefix(&root)
        .unwrap_or(&path)
        .display()
        .to_string()
}

/// Whether the backends emit calls of `name` inline, so that no runtime defines it: the SIMD
/// operations and the math operations (`velt_math_*`, rt_abi.md "SIMD", "Math operations"),
/// `velt_vir`'s `simd` tests and the verifier (math) check their declarations; the `velt_eh_*`
/// family (`velt_eh_try`, `velt_eh_catches`, `velt_eh_personality`), defined by the backend in
/// each object (docs/internals/design/unwinding.md); velt/arch's instructions (`velt_arch_*`),
/// LLVM's, one per row of `velt_vir::arch`'s table, whose tests check the declarations; the field
/// operations (`velt_field_*`, rt_abi.md "Field arithmetic"), checked by the verifier against
/// `velt_vir::field`; and WebAssembly's instructions (`velt_wasm_*`, rt_abi.md "WebAssembly's
/// instructions"), LLVM's on that target, checked by the verifier against `velt_vir::wasm`.
fn inline(name: &str) -> bool {
    [
        "velt_simd_",
        "velt_wasm_",
        "velt_field_",
        "velt_arch_",
        "velt_math_",
        "velt_eh_",
    ]
    .iter()
    .any(|p| name.starts_with(p))
}

/// Every extern std declares is emitted inline by the backends or served by the executor in Velt
/// (`SCHED_EXTERNS`, whose every call lowering replaces with a hook, on every target: velt_vir
/// `lower/sched.rs`), so no call reaches the linker.
#[test]
fn std_declares_only_externs_no_runtime_has_to_define() {
    let bad: Vec<String> = velt_declaration_list()
        .into_iter()
        .filter(|(name, _, _)| !inline(name) && !SCHED_EXTERNS.contains(&name.as_str()))
        .map(|(name, _, path)| format!("{name}: declared in {}", short(&path)))
        .collect();
    assert!(
        bad.is_empty(),
        "{} declarations no runtime defines:
{}",
        bad.len(),
        bad.join(
            "
"
        )
    );
}

/// std binds none of the executor's externs with `declare c`, a direct C call lowering keeps,
/// which would link to nothing.
#[test]
fn the_executors_externs_are_never_c_functions() {
    let mut sources = vec![];
    files(&repo().join("std"), "velt", &mut sources);
    let mut direct = vec![];
    for path in sources {
        let text = std::fs::read_to_string(&path).expect("std source");
        for line in text.lines().filter(|l| l.contains("declare c(")) {
            for name in SCHED_EXTERNS {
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

#[test]
fn the_parser_sees_the_whole_abi() {
    let decls = velt_declarations();
    assert!(decls.len() > 50, "found only {} declarations", decls.len());
    // An async declaration returns its future's pointer.
    let (params, ret) = &decls["velt_sched_latch_wait"].0;
    assert_eq!(
        (params.as_slice(), ret.as_str()),
        (&["u64".to_string()][..], "ptr")
    );
}
