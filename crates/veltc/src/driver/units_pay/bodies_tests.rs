use super::{names_much, uses_of, Used, FEW_FOR_BUILD, FEW_FOR_CHECK};

#[test]
fn each_way_has_a_limit_for_builds_and_one_for_checks() {
    for (check_only, few) in [(false, FEW_FOR_BUILD), (true, FEW_FOR_CHECK)] {
        for (by_unit, few) in [(false, few.0), (true, few.1)] {
            let whole = |functions| {
                let used = Used {
                    functions,
                    by_unit,
                    executor: false,
                    much: (false, false),
                    whole: None,
                };
                used.why_whole(check_only).is_some()
            };
            assert!(whole(few - 1) && !whole(few), "{check_only} {by_unit}");
        }
    }
}

/// Which of the builds of a program go by the unit, one after another, each of which uses as many
/// functions of std as a whole one and one by the unit count, and has the executor's own modules or not.
fn ways_with(builds: &[(usize, usize, bool)]) -> Vec<bool> {
    let mut last: Option<Used> = None;
    let mut goes = |&(whole, left, executor): &(usize, usize, bool)| {
        let by_unit = last.is_some_and(|u| u.why_whole(false).is_none());
        last = Some(Used {
            functions: if by_unit { left } else { whole },
            by_unit,
            executor,
            much: (false, false),
            whole: None,
        });
        by_unit
    };
    builds.iter().map(&mut goes).collect()
}

fn ways(builds: &[(usize, usize)]) -> Vec<bool> {
    let without = |&(whole, left): &(usize, usize)| (whole, left, false);
    ways_with(&builds.iter().map(without).collect::<Vec<_>>())
}

/// `await readFile(…)` goes by the unit though it uses fewer functions of std than either limit, and
/// goes whole again as soon as an edit takes it away.
#[test]
fn a_program_with_the_executor_s_modules_goes_by_the_unit() {
    let (reads, hello) = ((465, 378, true), (143, 39, false));
    let edits = [reads, reads, reads, hello, hello, reads, reads];
    let by_unit = [false, true, true, true, false, false, true];
    assert_eq!(ways_with(&edits), by_unit);
    assert_eq!(ways_with(&[(465, 378, false); 4]), [false; 4]);
}

/// A program between the two limits stays with the way it went, whatever its edits, and one that
/// crosses them changes its way once.
#[test]
fn a_program_between_the_limits_stays_with_the_way_it_went() {
    let (small, between, much) = ((141, 35), (559, 519), (689, 468));
    let edits = [small, between, between, small, between];
    assert_eq!(ways(&edits), [false; 5]);
    assert_eq!(ways(&[much; 6]), [false, true, true, true, true, true]);
    let edits = [much, between, between, much, between, small, between, small];
    let by_unit = [false, true, true, true, true, true, false, false];
    assert_eq!(ways(&edits), by_unit);
}

/// Which of the checks of a program go by the unit: as [`ways`] of builds.
fn checks(checks: &[(usize, usize)]) -> Vec<bool> {
    let mut last: Option<Used> = None;
    let mut goes = |&(whole, left): &(usize, usize)| {
        let by_unit = last.is_some_and(|u| u.why_whole(true).is_none());
        let used = Used {
            functions: if by_unit { left } else { whole },
            by_unit,
            executor: false,
            much: (false, false),
            whole: None,
        };
        last = Some(used.after(last));
        by_unit
    };
    checks.iter().map(&mut goes).collect()
}

/// What the unit is left tells little of what a whole check costs: two programs that leave it as many
/// go two ways, by what the last whole check of each looked at, and an edit that takes enough away
/// brings a program back.
#[test]
fn a_check_goes_by_what_a_whole_one_looks_at() {
    let limit = FEW_FOR_CHECK.0;
    assert_eq!(checks(&[(limit - 1, 90); 4]), [false; 4]);
    assert_eq!(checks(&[(limit, 90); 4]), [false, true, true, true]);
    assert_eq!(checks(&[(limit, 30); 4]), [false, true, true, true]);
    // A damaged note is no crash.
    let far = Used::parse(&format!("u---{0}:{0}:1", usize::MAX)).unwrap();
    assert!(far.why_whole(true).is_none());
    // An edit takes 20 functions away, the next one brings them back.
    let (much, less) = ((limit + 10, 90), (limit - 10, 70));
    let edits = [much, much, less, less, much, much];
    assert_eq!(checks(&edits), [false, true, true, false, false, true]);
}

#[test]
fn what_was_used_reads_back_and_a_damaged_one_is_none() {
    for text in ["w---0", "u+-+1076", "w-+-141", "u+++9", "u---86:118:90"] {
        assert_eq!(Used::parse(text).map(|u| u.text()).as_deref(), Some(text));
    }
    for text in [
        "",
        "w",
        "1076",
        "w---",
        "x---1",
        "w-?-1",
        "w--1",
        "w---1x",
        "w--ä7",
        "u---1:2",
        "u---1:2:3:4",
        "u---1::3",
    ] {
        assert_eq!(Used::parse(text), None, "{text}");
    }
}

#[test]
fn a_regular_expression_and_json_are_seen_in_a_text() {
    for text in [
        "/a/.test(s);",
        "s.split(/, */)",
        "const r = /[a-z]+/g;",
        "const f = (s: string) => /a/.test(s);",
        "function f() {\n  return /a/;\n}",
        "new RegExp(\"a\")",
    ] {
        assert!(names_much(false, text) && names_much(true, text), "{text}");
    }
    for text in [
        "// a comment\nconst n = a / b;",
        "/* a */ const n = 4 / 2 / 1;",
        "const u = \"https://veltlang.com/docs/\";",
        "const p = <p>a</p>;",
        "x /= 2;",
        "const j = \"JSON\";",
    ] {
        assert!(
            !names_much(false, text) && !names_much(true, text),
            "{text}"
        );
    }
    // A check knows most of JSON's functions without looking.
    for text in ["JSON.parse(s)", "JSON.stringify(v)"] {
        assert!(names_much(false, text) && !names_much(true, text), "{text}");
    }
}

/// One walk over the program's modules finds each use for itself, in whichever module it is.
#[test]
fn each_use_of_the_programs_code_is_found_on_its_own() {
    let uses = |text: &str| {
        let parsed = ["function plain(n: number) { return JSON; }", text].map(|t| {
            let (module, errors) = velt_syntax::parse_file(velt_common::FileId(0), t);
            assert!(errors.is_empty(), "{text}: {errors:?}");
            module
        });
        let u = uses_of(parsed.iter());
        [u.regex, u.json, u.tasks, u.message_getter]
    };
    for (n, text) in [
        (0, "const r = /ab+c/;"),
        (0, "const r = new RegExp(\"a\");"),
        (1, "function f(t: string) { return JSON.parse<number>(t); }"),
        (1, "console.log([1].map((n) => JSON.stringify(n)));"),
        (2, "async function f() {}"),
        (2, "const f = async () => 1;"),
        (2, "class A { async f() {} }"),
        (3, "class A { get message(): string { return \"\"; } }"),
    ] {
        let mut only = [false; 4];
        only[n] = true;
        assert_eq!(uses(text), only, "{text}");
    }
    let text = "class A { static get message(): string { return \"\"; } message2 = 1; }";
    assert_eq!(uses(text), [false; 4]);
}
