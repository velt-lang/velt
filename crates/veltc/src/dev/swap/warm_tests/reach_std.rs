//! A save whose code is the first to use something of std, and one that takes the last use away. What such a
//! save makes is compared with a cold build, as every reload of [`Differential`] is.

use super::differential::{Differential, Reload};

const SRC: &str = "import { other } from \"./other\";
const shown: string[] = [\"a\"];
function edited(n: number, s: string): void {
  try {
    // here
  } catch (e) { shown.push(\"caught\"); }
  shown.push(s);
}
function main() {
  edited(3, \"b\");
  console.log(shown.join(\" \"), other());
}
";
const OTHER: &str = "export function other(): string { return \"other\"; }\n";

const NUMBER: &str = "const step = 5; console.log(step * n);";
const MAP: &str =
    "const m = new Map<string, number>(); m.set(s, n); if (m.has(s)) shown.push(\"has\");";
const MAP_METHOD: &str =
    "const m = new Map<string, number>([[s, n]]); m.forEach((v, k) => { shown.push(k); });";
const ASYNC: &str = "void (async () => { await sleep(1); shown.push(\"late\"); })();";
const ANY: &str = "const a: any = { n, s }; shown.push(String(a.s));";
const SORT: &str = "shown.sort((a, b) => a < b ? -1 : 1);";
/// A hook that is a function of std's in Velt: it goes with its last call.
const POWER: &str = "shown.push(n ** 2 > 3 ? \"more\" : \"less\");";
const DATE: &str = "shown.push(new Date(0).toISOString());";
const REGEXP: &str = "if (/b+/.test(s)) shown.push(s.replace(/b/g, \"c\"));";
const JSON: &str = "shown.push(JSON.stringify({ n, s }));";
/// Its module makes the object when the program starts.
const STORAGE: &str = "shown.push(String(sessionStorage.length));";

fn started() -> Differential {
    Differential::start(&[("main.velt", SRC), ("other.velt", OTHER)]).expect("it builds")
}

fn with(line: &str) -> String {
    SRC.replace("// here", line)
}

/// What a save did: why it was checked cold, or why it was lowered whole, or that few functions were lowered.
fn saved(d: &mut Differential, text: &str) -> Result<Option<String>, String> {
    let before = d.spliced;
    match d.reload(&[("main.velt", text)]) {
        Reload::Refused(why) => Err(why),
        Reload::Warm if d.spliced > before => Ok(None),
        Reload::Warm => Ok(Some(d.whole.clone().unwrap_or_default())),
    }
}

/// The size of a collection is a number in the program's code, also where the save loads the collection's module.
const SIZES: [&str; 3] = [
    "const q = new Set<number>([n, 5, 6]); shown.push(String(q.size / 2));",
    "const m = new Map<string, number>([[s, n]]); shown.push(String(m.size / 2));",
    "const q = new Set<number>([n, 5, 6]); console.log(q.size);",
];

#[test]
fn a_size_from_a_part_of_std_a_save_loads_is_a_number() {
    for line in SIZES {
        let mut d = started();
        let first = saved(&mut d, &with(line));
        assert!(first.is_ok(), "{line}: {first:?}");
    }
}

#[test]
fn the_first_use_of_a_part_of_std_is_no_cold_check() {
    for line in [NUMBER, MAP, MAP_METHOD, SORT, DATE] {
        let mut d = started();
        let first = saved(&mut d, &with(line));
        assert!(first.is_ok(), "{line}: {first:?}");
    }
}

/// The first `await` loads the executor, whose modules have classes. The program prints (`console.log`), and
/// what writes the text of an `any` matches over all classes there are: that body was checked without them, so
/// the save is checked cold (`velt_sema` `units::asked::answered_otherwise_since`, the question `Classes`).
/// A known restart: whether a value of one of those classes can reach the match isn't told per class yet.
#[test]
fn the_first_use_of_async_is_a_cold_check_for_the_classes_it_loads() {
    let why = saved(&mut started(), &with(ASYNC)).expect_err(ASYNC);
    assert!(why.contains("a type that code asked about"), "{why}");
}

/// Once the kept check has the modules, only the edited code is lowered.
#[test]
fn a_part_of_std_that_was_used_before_is_lowered_in_addition() {
    for line in [MAP, ANY] {
        let mut d = started();
        let _ = saved(&mut d, &with(line));
        assert_eq!(saved(&mut d, SRC), Ok(None), "{line} taken out");
        assert_eq!(saved(&mut d, &with(line)), Ok(None), "{line} again");
        assert!(d.again.len() < 10, "{:?}", d.again);
    }
}

/// The function of std's that goes with its last use has no answer to compare any more.
#[test]
fn a_function_of_std_that_goes_with_its_last_use_has_no_answers() {
    for line in [
        POWER,
        "shown.push(Math.pow(n, 2) > 3 ? \"more\" : \"less\");",
    ] {
        let mut d = started();
        for text in [with(line), SRC.into(), with(line), SRC.into()] {
            let out = saved(&mut d, &text);
            assert!(out.is_ok(), "{line}: {out:?}");
        }
    }
}

/// What the text says decides what is live of std too: it is asked in such a save, also where the last version
/// was the first to reach something, and a text that names nothing is still a value alone, but where the edited
/// code holds a type of what it was the first to use.
#[test]
fn a_text_changed_after_a_first_use_of_std() {
    let src = SRC
        .replace(
            "const shown",
            "const deep = { a: { b: { c: { d: 1 } } } };\nconst shown",
        )
        .replace(
            "// here",
            "// here\n    console.log(\"it is %s, a text\", deep);",
        );
    let with = |line: &str, text: &str| {
        src.replace("// here", line)
            .replace("it is %s, a text", text)
    };
    for (line, plain) in [(POWER, true), (MAP_METHOD, false)] {
        let mut d =
            Differential::start(&[("main.velt", src.as_str()), ("other.velt", OTHER)]).unwrap();
        for (text, value) in [
            ("it is %s, a text", false),
            ("it is %s, another text", false),
            ("it is some text", false),
            ("it is some other text", true),
            ("it is %o, a text", false),
            ("it is %o, another text", false),
            ("it is some other text", false),
            ("it is a text", true),
        ] {
            let before = d.literals;
            let out = d.reload(&[("main.velt", &with(line, text))]);
            assert!(matches!(out, Reload::Warm), "{line}, {text}: {out:?}");
            let why = (d.kept.as_ref()).and_then(|k| k.more_than_literals());
            assert_eq!(
                d.literals > before,
                value && plain,
                "{line}, {text}: {why:?}"
            );
        }
    }
}

/// A module that can't be added to a check that has begun: the save is checked cold.
#[test]
fn a_module_whose_classes_extend_others_is_loaded_by_a_cold_check() {
    for line in [REGEXP, JSON] {
        let first = saved(&mut started(), &with(line));
        let why = first.expect_err(line);
        assert!(why.contains("a std module"), "{line}: {why}");
    }
}

/// The state every version shares has no place for it: the program is lowered whole, and starts again.
#[test]
fn a_module_with_state_of_its_own_is_lowered_whole() {
    let mut d = started();
    let out = d.reload(&[("main.velt", &with(STORAGE))]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    let whole = d.whole.as_deref().unwrap_or_default();
    assert!(whole.contains("module state"), "{whole}");
}

#[test]
fn many_saves_that_reach_std_give_what_a_cold_build_gives() {
    let lines = ["", NUMBER, MAP, MAP_METHOD, ASYNC, ANY, SORT, DATE];
    let mut d = started();
    let (mut at, mut warm) = (7usize, 0);
    for _ in 0..50 {
        at = (at * 31 + 17) % 1009;
        let out = saved(&mut d, &with(lines[at % lines.len()]));
        warm += usize::from(out.is_ok());
        // The version checked cold is where the next starts from. One that starts with a use goes on counting
        // what it counted once that is taken out, as the cold build of that save doesn't.
        if out.is_err() {
            d = started();
        }
    }
    assert!(warm > 25, "{warm} of 50 warm");
}

/// Code a save leaves alone reads a class of std that it doesn't name, and the save brings that name, and takes
/// it away again.
#[test]
fn a_first_name_of_a_class_that_other_code_reads_changes_none_of_it() {
    let blob = "const b = await new Response(\"abc\").blob(); shown.push(String(b.size / 2));";
    let bytes = "const b = new Uint8Array(3); shown.push(String(b.buffer.byteLength / 2));";
    let request = "shown.push(new Request(\"http://a/?x=1&y=2&z=3\").url);";
    for (left, line) in [
        (blob, "shown.push(String(new Blob([\"x\"]).size / 2));"),
        (
            blob,
            "shown.push(String(new File([\"x\"], \"n\").size / 2));",
        ),
        (
            blob,
            "const f = new FormData(); f.append(\"a\", \"b\"); shown.push(String(f.has(\"a\")));",
        ),
        (
            bytes,
            "shown.push(String(new DataView(new ArrayBuffer(3)).byteLength / 2));",
        ),
        (
            request,
            "shown.push(String(new URL(\"http://a/?x=1&y=2&z=3\").searchParams.size / 2));",
        ),
    ] {
        let (is_async, ret, call) = match left.contains("await") {
            true => ("async ", "Promise<void>", "await left(shown);"),
            false => ("", "void", "left(shown);"),
        };
        let left =
            format!("export {is_async}function left(shown: string[]): {ret} {{ {left} }}\n{OTHER}");
        let src = SRC.replace("{ other }", "{ left, other }").replace(
            "function main() {",
            &format!("{is_async}function main() {{\n  {call}"),
        );
        let files = [("main.velt", src.as_str()), ("other.velt", left.as_str())];
        let mut d = Differential::start(&files).expect("it builds");
        let put = src.replace("// here", line);
        // (Taken out of a program without a promise, it leaves std's `intPush`, which a cold build of it
        // hasn't: std's own code goes on printing its whole numbers by that, the same text.)
        let texts = match is_async.is_empty() {
            true => vec![&put],
            false => vec![&put, &src, &put],
        };
        for text in texts {
            // Each is compared with a cold build, whichever way it goes.
            _ = saved(&mut d, text);
        }
    }
}

/// `reads` holds an element it tested as what the test left, unless `advance` may put another there.
const HELD: &str = "const shown: string[] = [];
class Tokens {
  all: (string | null)[] = [\"a\", null];
  n = 0;
  advance(): void { this.n++; }
  reads(): void {
    if (this.all[0] !== null) { this.advance(); const v = this.all[0]; shown.push(v.toUpperCase()); }
  }
}
const t = new Tokens();
try { t.reads(); } catch (e) { shown.push(\"caught\"); }
console.log(shown.join());
";

/// The body that holds the element is one the save leaves alone.
#[test]
fn a_save_that_moves_elements_gives_what_a_cold_build_gives() {
    for (advance, warm) in [
        ("this.n += 2;", true),
        ("const more = 2; this.n = this.n * more;", true),
        ("this.n++; this.all.shift();", false),
        ("this.n++; this.all[0] = null;", false),
        ("this.n++; this.all = [null];", false),
    ] {
        let mut d = Differential::start(&[("main.velt", HELD)]).expect("it builds");
        let text = HELD.replacen("this.n++;", advance, 1);
        let first = saved(&mut d, &text);
        assert_eq!(first.is_ok(), warm, "{advance}: {first:?}");
    }
}

/// The save brings a file whose class puts another method in the place of the one `reads` calls.
#[test]
fn a_file_the_program_did_not_have_is_checked_whole() {
    let mut d = Differential::start(&[("main.velt", HELD)]).expect("it builds");
    let text = HELD
        .replacen(
            "const shown",
            "import { base } from \"./more\";\nconst shown",
            1,
        )
        .replacen("this.n++;", "this.n += base();", 1);
    let more = "export function base(): number { return 1; }
export class More { all: string[] = [\"a\"]; advance(): void { this.all.shift(); } }
";
    let out = d.reload(&[("main.velt", &text), ("more.velt", more)]);
    assert!(matches!(out, Reload::Refused(_)), "{out:?}");
}

/// `toI64()` gives the integer to a program that imports the class, and a number to one that names the global.
#[test]
fn a_first_global_bigint_beside_an_imported_one_is_checked_whole() {
    let line = "const b = BigInt(n); shown.push(String(b.toI64() / 2));";
    let imports = "import { BigInt } from \"velt/math\";
export function other(): string { return String(new BigInt(7).toI64() / 2); }
";
    let files = [("main.velt", SRC), ("other.velt", imports)];
    let mut d = Differential::start(&files).expect("it builds");
    let first = saved(&mut d, &with(line));
    let why = first.expect_err("a cold check");
    assert!(why.contains("the global `BigInt`"), "{why}");
}
