//! Unsafe code stays on the line after its `// SAFETY:` comment, wherever it stands and however
//! long the line is: formatting never changes whether a program compiles (#5559).

mod common;

use velt_common::FileId;
use velt_fmt::format_source;
use velt_syntax::unsafe_sites::{find, safety_comment, SiteKind};

/// Whether each piece of unsafe code in `src` has its safety comment, in source order.
fn covered(src: &str) -> Vec<bool> {
    let (module, _) = velt_syntax::parse_file(FileId(0), src);
    let sites = find(&module).sites;
    sites
        .iter()
        .map(|s| {
            let function = matches!(s.kind, SiteKind::Function(_));
            safety_comment(src, s.span.lo as usize, function)
        })
        .collect()
}

/// The formatter's guarantees, and that all unsafe code of `src`, which has its comments, keeps
/// them.
fn check(src: &str) -> Result<(), String> {
    if !common::parses(src) {
        return Err("the source does not parse".into());
    }
    let before = covered(src);
    if before.is_empty() || before.contains(&false) {
        return Err(format!("the source breaks the rule: {before:?}"));
    }
    common::check(src)?;
    let out = format_source(src).map_err(|d| format!("refused: {d:?}"))?;
    let after = covered(&out);
    if before != after {
        return Err(format!("{before:?} became {after:?}:\n{out}"));
    }
    Ok(())
}

/// Statements with unsafe code after `@S` (a safety comment, on its own line). `@U` is an unsafe
/// expression and `@N` a name, both of growing length.
const STATEMENTS: &[&str] = &[
    "@Sconst x = @U;",
    "@Slet x: Map<string, i32> = @U;",
    "@Sconst { a, b } = @U;",
    "@Sconst { a = @U, b } = o;",
    "@Sconst a = @N, b = @U;",
    "@Sconst a = @N; const b = @U;",
    "@Sthis.#status = @U;",
    "@Sthis.@N.@N.status = @U;",
    "@Sthis.@N[@N(1)] += @U;",
    "@Sreturn @U;",
    "@Sthrow new Error(@U);",
    "@S@U;",
    "@Sf(@U);",
    "@Sf(@N, @U);",
    "@Sf(@U, @N);",
    "@Sf(@N, @U, @N, { a: 1, b: @N });",
    "@Sf(@U, (x) => { g(x); });",
    "@Sf((x) => { g(x); }, @U);",
    "@Sf((x) => { g(x); return @N; }, @U, @N);",
    "@Sf(g(h(@N, @U), 1), 2);",
    "@Sf(@N, g(@N, h(@U)));",
    "@Snew Thing(@N, @U);",
    "@Sf(\n@N,\n@S@U,\n@N);",
    "f(\n@S@U,\n@N);",
    "f(@N,\n@Sg(@N, @U), 2);",
    "@Sconst g = () => @U;",
    "@Sconst g = (p: i64, q: i64) => @U;",
    "@Sconst g = (p: i64 = @U) => p;",
    "@Sconst g = (p: i64) => { return @U; };",
    "@Sconst g = (p: i64) => { return @U; }; // after",
    "@Sconst g = (p: i64) => { const a = @U; // why\n return a; };",
    "@Sconst g = (p: i64) => { const a = @U;\n f(a);\n\n return a; };",
    "@Sconst g = function () { return @U; };",
    "@Sxs.map((x) => @U);",
    "@Sxs.map((x) => { return @U; });",
    "xs.map((x) => {\n@Sreturn @U;\n});",
    "xs.filter((x) => x > 1).map((x) => {\n@Sreturn @U;\n}).filter((x) => f(@N)).join(@N);",
    "@Sxs.filter(@N).map((x) => @U).filter(@N).join(@N);",
    "@Sx = @U.a(@N).b(@N).c(@N);",
    "@Sxs.a(@U).b(@N).c(@N).d(@N);",
    "xs\n@S.a(@U)\n.b(@N).c(@N);",
    "@Sawait @U;",
    "@Sconst x = await @U;",
    "@Sconst x = await f(@N, @U);",
    "@Sconst x = `a ${@U} b`;",
    "@Sf(@N, `a ${@U} b ${@N}`);",
    "@Sf(@N, `a ${@U} b\n ${@N}`);",
    "@Sconst x = @N ? @U : @N;",
    "@Sconst x = @N ? @N : @U;",
    "@Sconst x = @U ? @N : @N;",
    "@Sconst x = @U ? @U : @U;",
    "const x = @N\n@S? @U\n: @N;",
    "const x = @N ?\n@S@U :\n@S@U;",
    "@Sconst x = @N + @U * 2;",
    "@Sconst x = @U + @N;",
    "@Sconst x = @N && @N || @U;",
    "const x = @N +\n@S@U;",
    "@Sconst x = (@U);",
    "@Sconst x = (@N + @U);",
    "const x =\n@S@U;",
    "const x =\n@Sf(@N, @U);",
    "const x = (\n@S@U);",
    "const x = (\n@Sf(@U, @N));",
    "const g = () =>\n@S@U;",
    "const g = () =>\n@Sf(@N, @U);",
    "const x = f(@N)(\n@S@U);",
    "@Sconst x = @U as i32;",
    "@Sconst x = f<string, @N>(@U) as Map<string, @N>;",
    "@Sconst x = -@U;",
    "@Sconst x = !f(@N, @U);",
    "@Sconst x = @U!;",
    "@Sconst x = xs[@U];",
    "@Sconst x = @U[@N];",
    "@Sconst x = { a: @U };",
    "@Sconst x = { a: @N, b: @U, c: @N };",
    "@Sconst x = { a: @N, b() { return @U; } };",
    "const x = {\n@Sa: @U,\nb: @N,\n@Sc: f(@N, @U) };",
    "@Sconst x = [@N, @U, @N];",
    "const x = [\n@S@U,\n@S@U];",
    "@Sconst x = [...@U, @N];",
    "@Sconst x = @U, y = @U;",
    "@Sf(@U, @U, @U);",
    // A comment before a later variable of a declaration is that one's.
    "let a = 1,\n@Sb = @U;",
    "@Slet a = @U,\n@Sb = @U, /* c */ c = @N;",
    "const a = @N, // why\n@S{ b, c } = f(@N, @U);",
    "const a = @N, b = f(\n@S@U, @N);",
    "@Sfor (let a = 1,\n@Sb = @U; a < b; a++) f(a);",
    // A comment on a line of its own after the kept one.
    "@Sf(@U,\n/* the size */\n@N, @N);",
    "@Sf(@N, @U,\n// the size\n@N, @N);",
    "@Sconst x = [@U,\n/* the size */\n@N, { a: @N }];",
    "@Sconst x = (@U)[\n@S@U];",
    "@Sif (@U) { f(@N); }",
    "@Sif (@N && @U) { f(@N); } else { g(); }",
    "@Sif (@N) { f(@U); }",
    "@Sif (@N) return @U;",
    "@Sif (@N) { unsafe { f(@N); } }",
    "if (@N)\n@Sreturn @U;",
    "if (@N) {\nf();\n}\n@Selse if (@U) { g(); }",
    "@Swhile (@U) { f(@N); }",
    "do { f(); }\n@Swhile (@N && @U);",
    "@Sfor (const x of @U) { f(x); }",
    "@Sfor (const x of f(@N, @U)) f(x);",
    "@Sfor (let i = @U; i < @N; i++) { f(i); }",
    "@Sfor (let i = 0; i < @U; i++) f(i);",
    "@Sswitch (@U) { case 1: f(); }",
    "switch (x) {\ncase 1:\n@Sreturn @U;\n@Scase 2: return @U;\n}",
    "@Stry { f(@U); } catch (e) { g(); }",
    "@Slabel: for (const x of @U) { f(x); }",
    "@Sunsafe { f(@N); g(); }",
    "@Sunsafe {}",
    "@Sf(@N); unsafe { g(@N); }",
    "@S{ unsafe { f(@N); } }",
    "@Sf(() => { unsafe { g(@N); } });",
    "@Sconst x = unsafe { f(unsafe { g(@N) }, @N) };",
    "@Sfunction inner(a: i64 = @U) { return a; }",
    "@Sfunction inner() { return @U; }",
    "@Sunsafe function inner(a: i64, b: Map<string, @N>): i64 { return a; }",
    "@Sf(/* first */ @N, /* second */ @U /* third */, @N);",
    "@Sconst x = @N /* why */ + @U; // after",
    "@Sf(@N, @U // after\n, @N);",
    "@Sconst x = /a b/g.test(@U);",
    "@Sconst x = f(async () => { await g(@N); return @U; }, @N);",
];

/// Class members and top-level items, on the same terms.
const ITEMS: &[&str] = &[
    "class C {\n@S#handle: i32 = @U;\n@Sstatic readonly @N: Map<string, i32> = @U;\nx = 1;\n}",
    "class C {\n@Sget x(): i32 { return @U; }\n@Sset x(v: i32) { f(@U, v); }\n}",
    "class C {\n@Sconstructor(p: i64 = @U) { this.p = p; }\n}",
    "class C {\n@Sstatic { f(@U); }\n}",
    "class C {\n@Sm(p: i64 = @U, q: @N): @N { return p; }\n}",
    "class C {\n@Sunsafe m(p: i64, q: Map<string, @N>): @N { return p; }\n}",
    "class C {\n@S@logged(@N) unsafe m(p: i64): @N { return p; }\n}",
    "class C {\n@logged(@N)\n@Sunsafe m(p: i64): @N { return p; }\n}",
    "class C {\n/**\n * Reads. Unsafe: `p` points at bytes.\n */\nstatic unsafe m(p: @N): @N { return p; }\n}",
    "class C { m() {\n@Sreturn @U;\n} }",
    "@Sclass C { x: i32 = @U; }",
    "@Sexport const x = @U;",
    "@Sexport default @U;",
    "@Sexport unsafe function f(p: i64, q: Map<string, @N>): @N { return p; }",
    "@S@logged(@N) unsafe function f(p: i64): i64 { return p; }",
    "@Sexport function f(p: @N) { return @U; }",
    "@Sconst a = @N; function f() { return @U; }",
    "export const a = 1,\n@Sb = @U;",
    "enum E {\n@SA = @U,\nB = 2,\n}",
];

/// The same in `.tsx` files.
const JSX: &[&str] = &[
    "@Sconst x = <p>{@U}</p>;",
    "@Sconst x = <p a={@U} b={@N} />;",
    "@Sconst x = <ul><li>{@N} and {@U}</li> <li>b</li></ul>;",
    "@Sf(<ul><li>a</li> <li>b</li></ul>, @U);",
    "@Sreturn @N ? <p>{@U}</p> : <b>{@N}</b>;",
    "const x = <p>\n{\n@S@U}\n</p>;",
    "const x = <p a={@N}\nb={\n@S@U} />;",
    "const x = <p>{f(@N, () => {\n@Sreturn @U;\n})}</p>;",
];

const COMMENTS: &[&str] = &[
    "// SAFETY: fine.\n",
    "// Why this is so:\n// SAFETY: the C function's contract is\n// met by the caller.\n",
    "/* SAFETY: fine. */\n",
    "/*\n * SAFETY: fine.\n */\n",
];

/// `shape` with its comments and its names and calls `n` characters long.
fn source(shape: &str, comment: &str, n: usize) -> String {
    let name = "n".repeat(n.max(1));
    let call = format!("unsafe {{ step({name}, {}) }}", "a".repeat(n / 2 + 1));
    let src = shape.replace("@S", comment);
    src.replace("@U", &call).replace("@N", &name)
}

/// Every shape at growing lengths: from nothing breaks, over each break by itself, to nothing
/// fits. The comments and line endings take turns.
fn check_all(shapes: &[&str], wrap: impl Fn(&str) -> String) {
    let mut failures = vec![];
    for shape in shapes {
        for (k, n) in (1..=110).step_by(9).enumerate() {
            let mut src = wrap(&source(shape, COMMENTS[k % COMMENTS.len()], n));
            if k % 3 == 2 {
                src = src.replace('\n', "\r\n");
            }
            if let Err(e) = check(&src) {
                failures.push(format!("{shape}\nn = {n}: {e}\nfrom:\n{src}"));
                break;
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} shapes:\n{}",
        failures.len(),
        shapes.len(),
        failures.join("\n----\n")
    );
}

#[test]
fn in_a_statement() {
    check_all(STATEMENTS, |s| {
        format!("async function main() {{\n  before();\n{s}\n  after();\n}}\n")
    });
}

#[test]
fn at_the_top_level_of_a_script() {
    let returns = |s: &&&str| !s.contains("return") && !s.contains("throw");
    let shapes: Vec<&str> = STATEMENTS.iter().filter(returns).copied().collect();
    check_all(&shapes, |s| format!("{s}\nafter();\n"));
}

#[test]
fn in_items_and_members() {
    check_all(ITEMS, |s| format!("{s}\n"));
}

#[test]
fn in_jsx() {
    check_all(JSX, |s| format!("function f() {{\n{s}\n}}\n"));
}

/// Deterministic xorshift generator.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    /// What stands between two parts: usually nothing, else a line break or a comment.
    fn gap(&mut self) -> &'static str {
        match self.below(24) {
            0 => "\n",
            1 => " /* c */ ",
            2 => " // c\n",
            3 => "\n/* c */\n",
            4 => "\n// c\n",
            5 | 6 => "\n// SAFETY: s\n",
            _ => "",
        }
    }

    fn name(&mut self) -> String {
        let len = match self.below(4) {
            0 => 5 + self.below(60),
            _ => 1 + self.below(8),
        };
        "n".repeat(len)
    }

    fn args(&mut self, depth: usize) -> String {
        let mut out = String::new();
        for i in 0..1 + self.below(3) {
            let comma = if i > 0 { "," } else { "" };
            let (gap, e) = (self.gap(), self.expr(depth));
            out += &format!("{comma} {gap}{e}{}", self.gap());
        }
        out
    }

    fn expr(&mut self, depth: usize) -> String {
        if depth == 0 {
            return self.name();
        }
        let d = depth - 1;
        let g = self.gap();
        match self.below(17) {
            0..=4 => format!("unsafe {{ {g}{} }}", self.expr(d)),
            5 | 6 => format!("{}({})", self.name(), self.args(d)),
            7 => format!("({}) =>{g} f({})", self.name(), self.args(d)),
            8 => format!("(x) => {{ {g}return {}; }}", self.expr(d)),
            9 => format!("{{ a: {g}{}, {} b: 1 }}", self.expr(d), self.gap()),
            10 => format!("[{}]", self.args(d)),
            11 => format!("({g}{})", self.expr(d)),
            12 => format!("(c ? {g}{} : {}{})", self.expr(d), self.gap(), self.expr(d)),
            13 => format!("({} +{g} {})", self.expr(d), self.expr(d)),
            14 => format!("`t ${{{}}} u`", self.expr(d)),
            15 => format!("await f({})", self.args(d)),
            _ => format!("n.a({}).b({}).c()", self.args(d), self.args(d)),
        }
    }

    fn statement(&mut self) -> String {
        let (e, g) = (self.expr(3), self.gap());
        match self.below(9) {
            0..=2 => format!("const x ={g} {e};"),
            3 => format!("let a = {e},{g} b = {};", self.expr(2)),
            4 => format!("return {e};"),
            5 => format!("this.x ={g} {e};"),
            6 => format!("if ({g}{e}) {{ {} return {}; }}", self.gap(), self.expr(2)),
            7 => format!("f({g}{e});"),
            _ => format!("for (const x of {g}{e}) {{ f(x); }}"),
        }
    }
}

/// Statements put together at random, with line breaks and comments between their parts: no
/// unsafe code loses its comment, and formatting twice changes nothing. A few are refused: a
/// comment inside a template literal (kept as written) for code after it, and a chain of calls
/// broken before such code. `VELT_FMT_RANDOM` sets how many are made.
#[test]
fn in_statements_made_at_random() {
    let (mut rng, mut failures, mut covering, mut refused) = (Rng(0x5559), vec![], 0, 0);
    let count = std::env::var("VELT_FMT_RANDOM").map_or(1500, |n| n.parse().expect("a number"));
    for _ in 0..count {
        let first = ["", "// SAFETY: s\n", "// SAFETY: s\n"][rng.below(3)];
        let src = format!("async function f() {{\n{first}{}\n}}\n", rng.statement());
        let before = covered(&src);
        if !common::parses(&src) || !before.contains(&true) {
            continue;
        }
        covering += 1;
        let out = match format_source(&src) {
            Ok(out) => out,
            Err(_) => {
                refused += 1;
                continue;
            }
        };
        let lost = (before.iter().zip(covered(&out))).any(|(b, a)| *b && !a);
        let failed = match common::check(&src) {
            Err(e) => Some(e),
            Ok(()) if lost => Some("lost its comment".to_string()),
            Ok(()) => None,
        };
        if let Some(e) = failed {
            failures.push(format!("{e}\nfrom:\n{src}to:\n{out}"));
        }
    }
    assert!(
        failures.is_empty() && covering > count / 5 && refused * 100 <= covering,
        "{} of {covering} ({refused} refused):\n{}",
        failures.len(),
        failures.join("\n----\n")
    );
}

#[test]
fn the_block_breaks_inside_its_braces() {
    let src = r#"class Setting {
  #status: i32;

  constructor(options: { name?: string; keep?: bool } = {}) {
    const name = new CString(options.name ?? "A");
    // SAFETY: NUL-terminated strings.
    this.#status = unsafe {
      rep_set(name, new CString(options.name ?? "a value"), options.keep ?? false ? 0 : 1)
    };
    // SAFETY: as above.
    const again = check("the second time", unsafe { rep_set(name, new CString(options.name ?? "b"), 1) }, name);
    // SAFETY: as above.
    if (again) { return unsafe { rep_set(name, new CString("a value that is rather long, all told"), 0) }; }
    const last =
      // SAFETY: as above.
      unsafe { rep_get(name) };
  }
}
"#;
    let want = r#"class Setting {
  #status: i32;

  constructor(options: { name?: string; keep?: bool } = {}) {
    const name = new CString(options.name ?? "A");
    // SAFETY: NUL-terminated strings.
    this.#status = unsafe {
      rep_set(name, new CString(options.name ?? "a value"), options.keep ?? false ? 0 : 1)
    };
    // SAFETY: as above.
    const again = check("the second time", unsafe {
      rep_set(name, new CString(options.name ?? "b"), 1)
    }, name);
    // SAFETY: as above.
    if (again) { return unsafe {
      rep_set(name, new CString("a value that is rather long, all told"), 0)
    }; }
    const last =
      // SAFETY: as above.
      unsafe { rep_get(name) };
  }
}
"#;
    assert_eq!(format_source(src).expect("formats"), want);
}

/// Unsafe code without a comment has nothing to stay next to: its layout is the usual one.
#[test]
fn without_a_comment_nothing_changes() {
    let src = format!(
        "const x = unsafe {{ f({}, {}) }};\n",
        "a".repeat(50),
        "b".repeat(50)
    );
    let (a, b) = ("a".repeat(50), "b".repeat(50));
    let want = format!("const x =\n  unsafe {{ f(\n    {a},\n    {b},\n  ) }};\n");
    assert_eq!(format_source(&src).expect("formats"), want);
}
