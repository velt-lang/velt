//! `CFunction<F>` declarations against C function pointer types (#2187 step 5).

use super::*;

/// A `CFunction<F>` (#2187 step 5) is compared with the C function pointer type part by part:
/// `qsort`'s comparator through glibc's typedef, a callback in a struct field, and one C writes
/// through a `T **`. A wrong parameter or result names where it differs, and the message shows
/// the declaration's own types (a callback's `CStr` as `CStr`, #4757).
#[test]
fn a_c_function_pointer_is_checked_part_by_part() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = dir.path().join("home");
    let header = "#include <stdint.h>\ntypedef struct ops { int64_t (*add)(int64_t, int64_t); void (*done)(void *); } ops;\nvoid ops_get(void (**out)(void *));\nvoid ops_run(const ops *o, int (*each)(const char *, ...));\nvoid each_name(int (*f)(int32_t));\n";
    let files = [("native/p.h", header)];
    let native = ", native: { c: { c: { headers: [\"<string.h>\", \"<stdlib.h>\"] }, p: { system: { default: \"p\" }, headers: [\"native/p.h\"] } } }";
    let lib = "import { CFunction, CStr, Out, Ptr, Ref } from \"velt/ffi\";\n\ntype Cmp = (a: Ptr<void>, b: Ptr<void>) => i32;\n\ndeclare c(\"c\") function qsort(base: Ptr<void>, n: usize, size: usize, cmp: CFunction<Cmp>): void;\ndeclare c struct ops { add: CFunction<(x: i64, y: i64) => i64>; done: CFunction<(p: Ptr<void>) => void> | null; }\ndeclare c(\"p\") function ops_get(out: Out<CFunction<(p: Ptr<void>) => void> | null>): void;\n";
    let args = ["check", "--target", "x86_64-unknown-linux-gnu"];
    let text = format!("{lib}{DECLS_STRLEN}{LEN}");
    project(dir.path(), native, &text, &files, ALLOW);
    let o = velt(dir.path(), &home, &args);
    assert!(o.status.success(), "{}", output(&o));
    for (wrong, says) in [
        (
            "declare c(\"c\") function qsort$wide(base: Ptr<void>, n: usize, size: usize, cmp: CFunction<(a: Ptr<void>, b: Ptr<void>) => i64>): void;\n",
            "its result: declare `i32`",
        ),
        (
            "declare c(\"c\") function qsort$one(base: Ptr<void>, n: usize, size: usize, cmp: CFunction<(a: Ptr<void>) => i32>): void;\n",
            "C passes it 2 argument(s)",
        ),
        (
            "declare c(\"p\") function ops_run(o: Ptr<ops>, each: CFunction<(s: Ptr<u8>) => i32>): void;\n",
            "variadic",
        ),
        (
            "declare c(\"c\") function qsort$void(base: Ptr<void>, n: usize, size: usize, cmp: Ptr<u8>): void;\n",
            "a `CFunction<F>` of its signature",
        ),
        (
            "declare c(\"p\") function each_name(f: CFunction<(s: CStr) => i32>): void;\n",
            "not the declaration's `CFunction<(CStr) => i32>`",
        ),
        (
            "declare c(\"p\") function each_name(f: CFunction<(s: CStr | null) => i32>): void;\n",
            "not the declaration's `CFunction<(CStr | null) => i32>`",
        ),
        (
            "declare c(\"p\") function each_name(f: CFunction<(s: CStr) => i32>): void;\n",
            "its parameter 1: a `CStr` is a `const char *`; declare `i32`",
        ),
    ] {
        let text = format!("{lib}{wrong}{DECLS_STRLEN}{LEN}");
        project(dir.path(), native, &text, &files, ALLOW);
        let o = velt(dir.path(), &home, &args);
        let out = output(&o);
        assert!(!o.status.success(), "{wrong}: {out}");
        assert!(out.contains(says), "{wrong}: {out}");
        assert!(!out.contains("StrBytes"), "{wrong}: {out}");
    }
}

/// `qsort`'s callback is `int (*)(const void *, const void *) __attribute__((cdecl))` in Windows'
/// headers, and one `CFunction<Compare>` declares it for every target (#8567).
#[test]
fn a_callback_is_read_on_every_target() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = dir.path().join("home");
    let decls = r#"import { CFunction, CString, Ptr } from "velt/ffi";

type Compare = (a: Ptr<void>, b: Ptr<void>) => i32;
declare c("c") function qsort(base: i32[], n: usize, size: usize, compare: CFunction<Compare>): void;
declare c("c") function strlen(s: CString): usize;

"#;
    let native = ", native: { c: { c: { headers: [\"<stdlib.h>\", \"<string.h>\"] } } }";
    project(dir.path(), native, &format!("{decls}{LEN}"), &[], ALLOW);
    for target in [
        "x86_64-unknown-linux-gnu",
        "x86_64-pc-windows-msvc",
        "aarch64-pc-windows-msvc",
    ] {
        let o = velt(dir.path(), &home, &["check", "--target", target]);
        assert!(o.status.success(), "{target}: {}", output(&o));
    }
    // One that returns another type is still told so.
    let wrong = decls.replace("b: Ptr<void>) => i32", "b: Ptr<void>) => i64");
    project(dir.path(), native, &format!("{wrong}{LEN}"), &[], ALLOW);
    let o = velt(
        dir.path(),
        &home,
        &["check", "--target", "x86_64-pc-windows-msvc"],
    );
    let out = output(&o);
    assert!(!o.status.success(), "{out}");
    assert!(out.contains("its result: declare"), "{out}");
}
