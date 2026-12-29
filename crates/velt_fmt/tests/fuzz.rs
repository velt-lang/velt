//! Layout-insensitivity: inserting random whitespace and newlines between the tokens of every
//! corpus file must not change the formatted output.
//!
//! Whitespace is only added where it cannot change what the formatter keeps from the layout:
//! never inside literals, comments, JSX text or JSX attribute strings, never on a line that has a
//! comment after the insertion point (a comment's line decides whether it trails the code before
//! it), and at most one newline into a run of whitespace that holds none (two would create a
//! blank line, which is preserved).
//!
//! Each file gets its own random sequence, seeded from its path, so adding a corpus file doesn't
//! change what the other files are tested with, and a failure reproduces on its own.
//!
//! When the output differs, the syntax trees tell lost or changed code ("CODE CHANGED") apart
//! from a layout difference.

mod common;

use common::{ast_shape, corpus, first_difference, parses};
use velt_fmt::format_source;

/// Deterministic xorshift generator (no external dependency needed).
struct Rng(u64);

impl Rng {
    /// A generator seeded from `path` (FNV-1a; never zero, which xorshift can't leave).
    fn for_path(path: &std::path::Path) -> Rng {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in path.to_string_lossy().replace('\\', "/").bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        Rng(h | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Byte offsets where whitespace may be inserted, with whether a newline is allowed there and
/// where the surrounding whitespace run starts (one run gets at most one inserted newline: two
/// would make a blank line, which the formatter keeps).
fn insertion_points(src: &str) -> Vec<(usize, bool, usize)> {
    let bytes = src.as_bytes();
    let mut code = vec![false; bytes.len() + 1];
    let mut comment_start = vec![false; bytes.len() + 1];
    mark_code(bytes, &mut code, &mut comment_start);
    let mut out = vec![];
    for i in 1..bytes.len() {
        let after_punct = code[i - 1] && matches!(bytes[i - 1], b'(' | b'[' | b'{' | b',' | b';');
        let in_space = code[i] && code[i - 1] && bytes[i].is_ascii_whitespace();
        if !(after_punct || in_space) {
            continue;
        }
        let line_end = src[i..].find('\n').map_or(bytes.len(), |n| i + n);
        if (i..line_end).any(|k| comment_start[k]) {
            continue;
        }
        let run_lo = src[..i].trim_end_matches(char::is_whitespace).len();
        let run_hi = i + (src[i..].len() - src[i..].trim_start_matches(char::is_whitespace).len());
        let newline_ok = !src[run_lo..run_hi].contains('\n')
            && !restricted(&src[..run_lo], &src[run_hi..])
            && !parts_safety_comment(src, run_lo, run_hi);
        out.push((i, newline_ok, run_lo));
    }
    out
}

/// Would a line break at `lo..hi` part unsafe code from the `// SAFETY:` comment on the line above?
/// The compiler refuses the program then, and the formatter keeps the comment's line only for a
/// program that has it (`format_source`).
fn parts_safety_comment(src: &str, lo: usize, hi: usize) -> bool {
    let start = src[..lo].rfind('\n').map_or(0, |n| n + 1);
    let mut above = src[..start].lines().rev().map(str::trim_start);
    let comment = above.by_ref().take_while(|l| l.starts_with("//"));
    let line = src[hi..].lines().next().unwrap_or("");
    line.contains("unsafe") && comment.into_iter().any(|l| l.contains("SAFETY:"))
}

#[test]
fn a_safety_comment_keeps_its_line() {
    let src = "// SAFETY: a.\n// More.\nlet b = unsafe { f(x) };\nlet c = unsafe { g(x) };\n";
    let at = |text: &str| src.find(text).expect("the text");
    for (before, parts) in [
        ("= unsafe { f", true),
        ("b =", true),
        ("f(x)", false),
        ("= unsafe { g", false),
    ] {
        let at = at(before);
        assert_eq!(parts_safety_comment(src, at - 1, at), parts, "{before}");
    }
}

/// Would a line break between `before` and `after` change the program? Automatic semicolon
/// insertion ends a statement at a line break after `return`, `throw`, `break`, `continue`,
/// `yield` and `async`, and before `=>`, postfix `++` / `--`, a non-null `!`, `as`,
/// `satisfies`, the type arguments of a type and a conditional type's `extends`; a modifier other than `static`, `get` and `set` before a line
/// break is a name, and so are `type`, `interface`, `declare`, `namespace` and `weak` (and `abstract` before `class`,
/// `unsafe` before `{`, `function` or a method).
fn restricted(before: &str, after: &str) -> bool {
    let word_start = before
        .rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .map_or(0, |k| k + 1);
    let word = &before[word_start..];
    let next_word: String = after
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
        .collect();
    matches!(
        word,
        "return"
            | "throw"
            | "break"
            | "continue"
            | "yield"
            | "async"
            | "readonly"
            | "public"
            | "private"
            | "protected"
            | "declare"
            | "override"
            | "abstract"
            | "unsafe"
            | "type"
            | "interface"
            | "namespace"
            | "weak"
    ) || ["=>", "++", "--", "!"].iter().any(|t| after.starts_with(t))
        || matches!(next_word.as_str(), "extends" | "as" | "satisfies")
        || (after.starts_with('<') && type_name_before(&before[..word_start], word))
}

/// Is `word` (after `before`) a type's name whose type arguments a `<` would start, in a type
/// position (not after `new`, `extends` or `implements`, where they may follow on the next line)?
/// Read from the spelling: a capitalized name or a primitive type.
fn type_name_before(before: &str, word: &str) -> bool {
    let type_like = word.starts_with(|c: char| c.is_ascii_uppercase())
        || matches!(
            word,
            "string" | "number" | "boolean" | "bigint" | "symbol" | "object"
        );
    let before = before.trim_end();
    type_like
        && !["new", "extends", "implements"]
            .iter()
            .any(|k| before.ends_with(k))
}

/// Where the scanner is: inside braces in code, a JSX tag or JSX children.
#[derive(Clone, Copy, PartialEq)]
enum Ctx {
    Brace,
    JsxTag { closing: bool },
    JsxChildren,
}

/// The byte after the template literal starting with the backtick at `i`: its `${ … }`
/// substitutions are followed to their closing brace, past strings and the templates nested in
/// them (`${f(`${x}`)}`), whose backticks don't end the outer one.
fn template_end(bytes: &[u8], mut i: usize) -> usize {
    i += 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'`' => return i + 1,
            b'$' if bytes.get(i + 1) == Some(&b'{') => {
                i += 2;
                let mut depth = 1usize;
                while i < bytes.len() && depth > 0 {
                    match bytes[i] {
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        b'`' => {
                            i = template_end(bytes, i);
                            continue;
                        }
                        q @ (b'"' | b'\'') => {
                            i += 1;
                            while i < bytes.len() && bytes[i] != q && bytes[i] != b'\n' {
                                i += if bytes[i] == b'\\' { 2 } else { 1 };
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    i
}

/// Marks bytes that are plain code (not inside strings, templates, regular expressions,
/// comments, JSX text or JSX attribute strings).
fn mark_code(bytes: &[u8], code: &mut [bool], comment_start: &mut [bool]) {
    let mut i = 0;
    let mut stack: Vec<Ctx> = vec![];
    while i < bytes.len() {
        let c = bytes[i];
        match stack.last() {
            Some(Ctx::JsxChildren) => {
                i = jsx_children_byte(bytes, i, code, &mut stack);
                continue;
            }
            Some(&Ctx::JsxTag { closing }) if !is_comment_start(bytes, i) => {
                i = jsx_tag_byte(bytes, i, closing, code, &mut stack);
                continue;
            }
            _ => {}
        }
        match c {
            b'"' | b'\'' => {
                i += 1;
                while i < bytes.len() && bytes[i] != c && bytes[i] != b'\n' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            // Templates (with their substitutions) are opaque.
            b'`' => i = template_end(bytes, i),
            b'/' if is_comment_start(bytes, i) => {
                comment_start[i] = true;
                let (close, extra): (&[u8], usize) = if bytes[i + 1] == b'*' {
                    (b"*/", 2)
                } else {
                    (b"\n", 0)
                };
                i = (i + 2..bytes.len())
                    .find(|&k| bytes[k..].starts_with(close))
                    .map_or(bytes.len(), |k| k + extra);
            }
            b'/' if regex_may_start(bytes, i) => i = regex_end(bytes, i),
            _ => {
                code[i] = true;
                match c {
                    b'{' => stack.push(Ctx::Brace),
                    b'}' if stack.last() == Some(&Ctx::Brace) => {
                        stack.pop();
                    }
                    b'<' if jsx_may_start(bytes, i) => stack.push(Ctx::JsxTag { closing: false }),
                    _ => {}
                }
                i += 1;
            }
        }
    }
}

fn is_comment_start(bytes: &[u8], i: usize) -> bool {
    bytes[i] == b'/' && matches!(bytes.get(i + 1), Some(b'/' | b'*'))
}

/// One step between JSX tags: text is not code; `{`, `<` and `</` are.
fn jsx_children_byte(bytes: &[u8], i: usize, code: &mut [bool], stack: &mut Vec<Ctx>) -> usize {
    match bytes[i] {
        b'{' => {
            code[i] = true;
            stack.push(Ctx::Brace);
            i + 1
        }
        b'<' => {
            code[i] = true;
            let closing = bytes.get(i + 1) == Some(&b'/');
            stack.push(Ctx::JsxTag { closing });
            i + 1 + usize::from(closing)
        }
        _ => i + 1,
    }
}

/// One step inside a JSX tag: attribute strings are not code; `{` opens an expression, `<` an
/// element as an attribute value, and `>` / `/>` end the tag.
fn jsx_tag_byte(
    bytes: &[u8],
    i: usize,
    closing: bool,
    code: &mut [bool],
    stack: &mut Vec<Ctx>,
) -> usize {
    let c = bytes[i];
    match c {
        b'"' | b'\'' => (i + 1..bytes.len())
            .find(|&k| bytes[k] == c)
            .map_or(bytes.len(), |k| k + 1),
        b'/' | b'>' => {
            let self_closing = c == b'/' && bytes.get(i + 1) == Some(&b'>');
            if c == b'>' || self_closing {
                stack.pop();
                if closing && stack.last() == Some(&Ctx::JsxChildren) {
                    stack.pop();
                } else if !closing && !self_closing {
                    stack.push(Ctx::JsxChildren);
                }
            }
            code[i] = true;
            i + 1 + usize::from(self_closing)
        }
        _ => {
            code[i] = true;
            match c {
                b'{' => stack.push(Ctx::Brace),
                b'<' => stack.push(Ctx::JsxTag { closing: false }),
                _ => {}
            }
            i + 1
        }
    }
}

/// Does a `<` at `i` start a JSX element? Approximates the parser, which starts one where an
/// expression starts and a name or `>` follows, unless it is a generic arrow (`<T,`, `<T extends`,
/// or `<T>(` with `=>` later on the line, as `velt fmt` prints them) or an optional method's
/// type parameters (`m?<T>(`).
fn jsx_may_start(bytes: &[u8], i: usize) -> bool {
    let next = bytes.get(i + 1).copied().unwrap_or(0);
    if !(next.is_ascii_alphabetic() || matches!(next, b'_' | b'$' | b'>')) {
        return false;
    }
    let before = std::str::from_utf8(&bytes[..i]).unwrap_or("").trim_end();
    let operand_expected = before.ends_with("return")
        || matches!(
            before.bytes().last(),
            None | Some(
                b'(' | b',' | b'=' | b':' | b'[' | b'!' | b'&' | b'|' | b'?' | b'{' | b';' | b'>'
            )
        );
    let rest = std::str::from_utf8(&bytes[i + 1..]).unwrap_or("");
    let after_name = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
    let after_name = after_name.trim_start();
    let line = after_name.split('\n').next().unwrap_or("");
    // An optional method's type parameters (`map?<T>(x: T): T;`): `?` right after the name.
    let optional_method = i >= 2
        && bytes[i - 1] == b'?'
        && (bytes[i - 2].is_ascii_alphanumeric() || matches!(bytes[i - 2], b'_' | b'$'));
    let generic = after_name.len() < rest.len()
        && (after_name.starts_with(',')
            || after_name.starts_with("extends ")
            || (after_name.starts_with(">(") && (optional_method || line.contains("=>"))));
    operand_expected && !generic
}

/// Does a `/` at `i` start a regular expression literal (no operand before it)?
fn regex_may_start(bytes: &[u8], i: usize) -> bool {
    let before = bytes[..i].trim_ascii_end();
    // `x! / 2`, `f()! / 2`: a non-null assertion follows its operand directly in the corpus.
    let asserted = before.strip_suffix(b"!").and_then(|x| x.last());
    if asserted.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$' | b')' | b']'))
    {
        return false;
    }
    // `for (const x of /b/…)`: an operand is before the keyword, none before a variable `of`.
    let bound = before.strip_suffix(b" of").and_then(|x| x.last());
    if bound.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$' | b']' | b'}')) {
        return true;
    }
    let words: [&[u8]; 2] = [b"return", b"case"];
    if let Some(rest) = words.iter().find_map(|w| before.strip_suffix(*w)) {
        // Not a longer name's end (`myreturn / 2`) or a member (`x.return / 2`).
        return !rest
            .last()
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$' | b'.' | b'#'));
    }
    before.ends_with(b"=>")
        || matches!(
            before.last(),
            None | Some(b'(' | b',' | b'=' | b':' | b'[' | b'!' | b'&' | b'|' | b'?' | b'{' | b';')
        )
}

#[test]
fn a_slash_starts_a_regex_only_where_no_operand_is_before_it() {
    let starts = |src: &str| {
        let at = src.find('/').expect("the text has a slash");
        regex_may_start(src.as_bytes(), at)
    };
    for src in [
        "/b/",
        "const p = (): any => /b/;",
        "const p = () =>\n  /b/;",
        "return /b/;",
        "{ return  /b/; }",
        "{ /b/.test(s); }",
        "f(); /b/.test(s);",
        "s.replace(/b/, x)",
        "c ? /b/ : a",
        "const re = /b/;",
        "a && !/b/.test(s)",
        "case /b/.test(s): f();",
        "for (const x of /b/.exec(s)) f();",
    ] {
        assert!(starts(src), "a regex: {src}");
    }
    for src in [
        "(a + b) / 2",
        "n / 2",
        "n/2",
        "xs[0] / 2",
        "4 / 2",
        "n! / 2",
        "f()! / 2",
        "a > /b/",
        "myreturn / 2",
        "it.return / 2",
        "it.case / 2",
        "1 + of / 2",
    ] {
        assert!(!starts(src), "no regex: {src}");
    }
}

/// The byte after the regular expression literal starting at `i` (body and flags).
fn regex_end(bytes: &[u8], i: usize) -> usize {
    let (mut k, mut class) = (i + 1, false);
    while k < bytes.len() && bytes[k] != b'\n' {
        match bytes[k] {
            b'\\' => k += 1,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => break,
            _ => {}
        }
        k += 1;
    }
    k += 1;
    while k < bytes.len() && bytes[k].is_ascii_alphabetic() {
        k += 1;
    }
    k
}

fn perturb(src: &str, rng: &mut Rng) -> String {
    let points = insertion_points(src);
    let mut out = String::with_capacity(src.len() * 2);
    let mut last = 0;
    // The run that already got its newline.
    let mut broken_run = None;
    for (at, newline_ok, run) in points {
        if rng.below(3) != 0 {
            continue;
        }
        out.push_str(&src[last..at]);
        last = at;
        for _ in 0..=rng.below(3) {
            let choices: &[char] = if newline_ok && broken_run != Some(run) {
                &[' ', '\t', '\n']
            } else {
                &[' ', '\t']
            };
            let c = choices[rng.below(choices.len() as u64) as usize];
            if c == '\n' {
                broken_run = Some(run);
            }
            out.push(c);
        }
    }
    out.push_str(&src[last..]);
    out
}

#[test]
fn extra_whitespace_does_not_change_the_output() {
    let mut failures = vec![];
    for path in corpus() {
        let mut rng = Rng::for_path(
            path.strip_prefix(env!("CARGO_MANIFEST_DIR"))
                .unwrap_or(&path),
        );
        let src = std::fs::read_to_string(&path).unwrap();
        // Files that do not parse, or have a `this` parameter, are refused (`corpus.rs`).
        if !parses(&src) || velt_syntax::first_this_param(&src).is_some() {
            continue;
        }
        let expected = format_source(&src).unwrap();
        for round in 0..3 {
            let noisy = perturb(&src, &mut rng);
            match format_source(&noisy) {
                Ok(got) if got == expected => {}
                Ok(got) if ast_shape(&got) != ast_shape(&src) => failures.push(format!(
                    "{} (round {round}): CODE CHANGED, not only layout: {}",
                    path.display(),
                    first_difference(&expected, &got)
                )),
                Ok(got) => failures.push(format!(
                    "{} (round {round}): layout differs: {}",
                    path.display(),
                    first_difference(&expected, &got)
                )),
                Err(d) => failures.push(format!(
                    "{}: perturbed source refused: {d:?}",
                    path.display()
                )),
            }
        }
    }
    assert!(failures.is_empty(), "\n{}\n", failures.join("\n"));
}

#[test]
fn jsx_text_and_attribute_strings_are_not_perturbed() {
    let src = "const a = <p t='x, y'>Hello, world ( {f(b, c)} </p>;\nconst g = <T,>(x: T) => x;\n";
    let points: Vec<usize> = insertion_points(src)
        .into_iter()
        .map(|(at, _, _)| at)
        .collect();
    let after = |needle: &str| src.find(needle).unwrap() + needle.len();
    assert!(!points.contains(&after("x,")), "{points:?}");
    assert!(!points.contains(&after("Hello,")), "{points:?}");
    assert!(!points.contains(&after("world (")), "{points:?}");
    assert!(points.contains(&after("{f(")), "{points:?}");
    assert!(points.contains(&after("(b,")), "{points:?}");
    assert!(points.contains(&after("<T,")), "{points:?}");
}

/// An optional method's type parameters (`map?<T>(x: T): T;`) start no JSX element: the code
/// after them is still code, and a later template stays opaque.
#[test]
fn an_optional_generic_method_starts_no_jsx() {
    let src = "class H {\n  map?<T>(x: T): T;\n}\nconst f = (k: string): string => `got ${k}`;\nf(1, 2);\n";
    let points: Vec<usize> = insertion_points(src)
        .into_iter()
        .map(|(at, _, _)| at)
        .collect();
    let after = |needle: &str| src.find(needle).unwrap() + needle.len();
    assert!(!points.contains(&after("${")), "{points:?}");
    assert!(points.contains(&after("f(1,")), "{points:?}");
}

#[test]
fn perturbing_never_adds_a_blank_line() {
    // Members on one line: every gap between them may get a newline, but never two.
    let src = "interface Page<T> { items: T[]; total: number; email?: string }\n";
    for seed in 1..2000u64 {
        let noisy = perturb(src, &mut Rng(seed));
        assert!(!noisy.contains("\n\n"), "seed {seed}:\n{noisy}");
        assert_eq!(
            format_source(&noisy).unwrap(),
            format_source(src).unwrap(),
            "seed {seed}"
        );
    }
}

/// The perturbed input from #414 (two newlines in one gap made a blank line): the formatter keeps
/// the blank line and both members. The fuzz failure was a layout difference, not lost code.
#[test]
fn a_blank_line_between_members_keeps_both() {
    let src = "interface User extends\n\t  Base {\n \n name: \t string;\t\n\n email?: string }\n";
    let got = format_source(src).unwrap();
    assert_eq!(
        got,
        "interface User extends Base {\n  name: string;\n\n  email?: string;\n}\n"
    );
    assert_eq!(ast_shape(&got), ast_shape(src));
}
