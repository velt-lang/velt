//! Errors of logical assignments and of reads before a later declaration, each reported once
//! (#2296, #2333).

mod common;

use common::programs::err_src;

#[test]
fn an_optional_target_of_a_logical_assignment_is_only_an_invalid_left_hand_side() {
    let forms = ["h.o?.x ??= 1", "q?.[i++] ??= 2", "h.o?.x ||= 3"];
    for form in forms {
        let src = format!(
            "interface O {{ x?: number }}\ninterface H {{ o?: O }}\nconst h: H = {{ o: {{}} }};\nconst q: (number | undefined)[] | undefined = [undefined];\nlet i = 0;\n{form};\n"
        );
        let e = err_src(&src);
        assert_eq!(e.matches("error:").count(), 1, "`{form}`: one error:\n{e}");
        assert!(e.contains("invalid left-hand side"), "`{form}`:\n{e}");
    }
}

#[test]
fn a_readonly_struct_field_assigned_logically_is_reported_once() {
    for op in ["??=", "||=", "&&="] {
        let src = format!(
            "struct S {{ v: number | undefined }}\nconst ss: S[] = [{{ v: undefined }}];\nss[0].v {op} 5.0;\n"
        );
        let e = err_src(&src);
        let n = e.matches("struct fields are readonly").count();
        assert_eq!(n, 1, "`{op}` reports the readonly field once:\n{e}");
    }
}

#[test]
fn a_read_before_a_later_declaration_in_a_script_is_not_also_not_found() {
    // `k` of the root file's statements moves into the generated `main`, so `f` sees no outer
    // `k`: the read is still the one before the later declaration.
    let src = "const k = 1;\nfunction f(): void {\n  console.log(k);\n  const k = 2;\n}\nf();\n";
    let e = err_src(src);
    assert!(e.contains("`k` is used before its declaration"), "{e}");
    assert!(!e.contains("cannot find"), "{e}");
    assert_eq!(e.matches("error:").count(), 1, "{e}");
}
