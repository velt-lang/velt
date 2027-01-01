use super::*;

/// What `opt` may leave, with the names and strings that a careless reader stumbles on.
const MODULE: &str = r##"; ModuleID = '<stdin>'
source_filename = "a"
target triple = "wasm32-unknown-unknown"

%T = type { i32, ptr }

@text = private unnamed_addr constant [19 x i8] c" global @first !9\22\00", align 1
@table = internal constant <{ ptr, ptr }> <{ ptr @first, ptr @text }>, align 8
@"odd name" = internal unnamed_addr global %T zeroinitializer, align 8
@low = external addrspace(1) global i32
@open = local_unnamed_addr global i32 7, align 4
@mine = private constant i32 3, align 4
@llvm.compiler.used = appending global [1 x ptr] [ptr @third], section "llvm.metadata"

@also = dso_local alias i32 (), ptr @velt_main

; Function Attrs: nounwind
define internal fastcc noundef range(i32 0, 9) i32 @first(ptr noundef captures(none) %p, i32 %"a @b") unnamed_addr #0 personality ptr @pers {
entry:
  %x = load i32, ptr %p, align 4, !tbaa !1
  %y = call i32 @outer(ptr @text, i32 %"a @b") ; @nobody !7
  %t = load i32, ptr @mine, align 4
  %s = add i32 %x, %y
  %u = add i32 %s, %t
  %c = and i32 %u, 7
  ret i32 %c
}

define dso_local noundef i32 @velt_main() #0 {
entry:
  %v = load i32, ptr @open, align 4, !tbaa !1
  %l = load i32, ptr addrspace(1) @low, align 4
  %i = load ptr, ptr @also, align 4
  call void %i(), !callees !6
  %f = call fastcc i32 @first(ptr @text, i32 %v), !range !4
  %o = add i32 %f, %l
  ret i32 %o
}

define internal void @third() #1 {
entry:
  store i32 1, ptr @"odd name", align 8
  store i32 2, ptr @open, align 4
  %p = load ptr, ptr @table, align 4
  %r = call i32 %p(ptr @table, i32 0)
  ret void
}

define internal void @fourth() #1 {
entry:
  store i32 4, ptr @open, align 4
  ret void
}

declare i32 @outer(ptr, i32) local_unnamed_addr #1

declare i32 @pers(...)

attributes #0 = { nounwind }
attributes #1 = { noinline nounwind "note"="@first" }

!named = !{!5}

!0 = !{!"root @first"}
!1 = !{!2, !2, i64 0}
!2 = !{!"number", !0, i64 0}
!3 = !{!"unused"}
!4 = !{i32 0, i32 9}
!5 = !{i32 1}
!6 = !{ptr @fourth}
"##;

fn cut(module: &str) -> Parts<'_> {
    let parts = Parts::of(module, 200).expect("is cut");
    assert!(parts.count() > 1);
    parts
}

fn texts(tag: &str) -> Vec<String> {
    let parts = cut(MODULE);
    (0..parts.count())
        .map(|n| parts.text(n, tag).unwrap())
        .collect()
}

/// Every definition is in one part, and a part declares what it names of the others.
#[test]
fn a_definition_is_in_one_part_and_declared_in_those_that_name_it() {
    let texts = texts("");
    let of = |line: &str| -> Vec<usize> {
        let has = |t: &&String| t.lines().any(|l| l == line);
        (0..texts.len()).filter(|&i| has(&&texts[i])).collect()
    };
    for defined in [
        r#"@text = hidden unnamed_addr constant [19 x i8] c" global @first !9\22\00", align 1"#,
        "@table = internal constant <{ ptr, ptr }> <{ ptr @first, ptr @text }>, align 8",
        r#"@"odd name" = internal unnamed_addr global %T zeroinitializer, align 8"#,
        "@open = local_unnamed_addr global i32 7, align 4",
        "@mine = private constant i32 3, align 4",
        "@also = dso_local alias i32 (), ptr @velt_main",
        "define dso_local noundef i32 @velt_main() #0 {",
        r#"define hidden fastcc noundef range(i32 0, 9) i32 @first(ptr noundef captures(none) %p, i32 %"a @b") unnamed_addr #0 personality ptr @pers {"#,
    ] {
        assert_eq!(
            of(defined).len(),
            1,
            "{defined}\n{}",
            texts.join("\n=====\n")
        );
    }
    for declared in [
        "@text = external hidden unnamed_addr constant [19 x i8], align 1",
        "@open = external local_unnamed_addr global i32, align 4",
        r#"declare hidden fastcc noundef range(i32 0, 9) i32 @first(ptr noundef captures(none) %p, i32 %"a @b") unnamed_addr #0"#,
    ] {
        assert!(
            !of(declared).is_empty(),
            "{declared}\n{}",
            texts.join("\n=====\n")
        );
    }
    // Metadata takes along what it names.
    let called = of("!6 = !{ptr @fourth}");
    assert_eq!(called.len(), 1);
    assert_eq!(of("declare hidden void @fourth() #1"), called);
    assert_eq!(of("define hidden void @fourth() #1 {").len(), 1);
    // What a part doesn't name isn't in it, metadata neither.
    assert_eq!(
        of("declare i32 @outer(ptr, i32) local_unnamed_addr #1").len(),
        1
    );
    assert_eq!(of("@low = external addrspace(1) global i32").len(), 1);
    assert!(of(r#"!3 = !{!"unused"}"#).is_empty());
    assert_eq!(of(r#"!0 = !{!"root @first"}"#).len(), 2);
    assert_eq!(of("!5 = !{i32 1}").len(), texts.len());
}

/// A module that is one of several puts its tag behind the local names it shares, everywhere, and
/// behind no other.
#[test]
fn a_shared_local_name_gets_the_module_s_tag() {
    let all = texts(".u3").join("\n");
    let code = |name: &str| {
        let strings = [
            "c\" global @first !9",
            "\"note\"=\"@first\"",
            "root @first",
            "%\"a @b\"",
        ];
        let text = strings.iter().fold(all.clone(), |t, s| t.replace(s, ""));
        text.matches(name).count()
    };
    assert!(code("@first.u3") >= 4, "{all}");
    assert_eq!(code("@first"), code("@first.u3"), "{all}");
    assert_eq!(code("@text"), code("@text.u3"), "{all}");
    assert_eq!(
        code("@mine.u3") + code("@open.u3") + code("@velt_main.u3"),
        0,
        "{all}"
    );
}

/// The parts are modules that `llc` compiles (their tables of symbols fit: velt_link's and the
/// wasm goldens link such objects).
#[test]
fn llc_takes_the_parts() {
    let Some(tools) = crate::find_wasm_tools() else {
        eprintln!("note: opt/llc not available; skipping the parts of a module");
        return;
    };
    let target = crate::target::normalize("wasm32-unknown-unknown").unwrap();
    for tag in ["", ".u3"] {
        for text in texts(tag) {
            let object = crate::llc::assemble(&tools, text.as_bytes(), &target, "-O3");
            let object = object.unwrap_or_else(|e| panic!("{e}\n{text}"));
            assert_eq!(&object[..4], b"\0asm");
        }
    }
}

/// A module with what this doesn't know stays whole, as a small one does.
#[test]
fn a_module_with_something_else_is_not_cut() {
    assert!(Parts::of(MODULE, MODULE.len()).is_none());
    for (line, more) in [
        ("\n!named = ", "\n!llvm.dbg.cu = !{!5}\n!named = "),
        ("\n@open = ", "\nmodule asm \"x\"\n@open = "),
        (
            "\n@open = ",
            "\n@b = global ptr blockaddress(@first, %entry)\n@open = ",
        ),
        ("\n!3 = !{!\"unused\"}", "\n!3 = !{ptr @nowhere}"),
        (
            "define internal void @third",
            "define available_externally void @third",
        ),
        ("\n@open = ", "\n@0 = private constant i32 7\n@open = "),
        // An alias that another part calls.
        ("i32 @outer(ptr @text", "i32 @also(ptr @text"),
    ] {
        let module = MODULE.replacen(line, more, 1);
        assert_ne!(module, MODULE, "{line}");
        assert!(Parts::of(&module, 200).is_none(), "{more}");
    }
}
