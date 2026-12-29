//! The programs: what throws ([`WHATS`]), where ([`WHERES`]), and who takes it ([`Takers`]).
//!
//! What a program does with an error may depend on the whole of it: whether it has a `catch`
//! anywhere, or a promise's handler. So the cases that share a program are those of one error and
//! one kind of taker, and each program is made twice, the second time with a `try … catch` that
//! never runs ([`Program::velt`]). `CASE` in the environment picks the case a run takes.

use std::fmt::Write as _;

/// What throws.
pub struct What {
    pub name: &'static str,
    /// Its declarations.
    decls: &'static str,
    /// The statement that throws.
    stmt: &'static str,
    /// The statement in Node, where it is another one.
    node: Option<&'static str>,
}

const fn what(name: &'static str, decls: &'static str, stmt: &'static str) -> What {
    What {
        name,
        decls,
        stmt,
        node: None,
    }
}

pub const WHATS: &[What] = &[
    what("missing method", "const a: any = { x: 1 };", "a.nope();"),
    what("call of undefined", "const a: any = undefined;", "a();"),
    what("member of null", "const a: any = null;", "console.log(a.x);"),
    what(
        "getter",
        "class Got { get x(): number { throw new RangeError(\"getter\"); } }\nconst a: any = new Got();",
        "console.log(a.x);",
    ),
    what(
        "valueOf",
        "class Val { valueOf(): number { throw new RangeError(\"valueOf\"); } }\nconst a: any = new Val();",
        "console.log(\"\" + a);",
    ),
    what(
        "trap",
        "const a: any = new Proxy({ x: 1 } as any, { get: (_t: any, _k: any): any => { throw new RangeError(\"trap\"); } });",
        "console.log(a.x);",
    ),
    what("throw", "", "throw new RangeError(\"thrown\");"),
    // Node checks no cast: there the statement throws what Velt's cast does.
    What {
        name: "cast",
        decls: "const a: any = \"text\";",
        stmt: "console.log((a as number) + 1);",
        node: Some("throw new TypeError(\"the value is not a number (it is a string)\");"),
    },
];

/// Where it throws: a declaration whose call throws, `$` standing for the statement.
struct Where {
    name: &'static str,
    decl: &'static str,
    call: &'static str,
    /// The call gives a promise.
    is_async: bool,
}

const fn place(
    name: &'static str,
    decl: &'static str,
    call: &'static str,
    is_async: bool,
) -> Where {
    Where {
        name,
        decl,
        call,
        is_async,
    }
}

const WHERES: &[Where] = &[
    place(
        "function",
        "function plain(): void { console.log(\"in\"); $ console.log(\"on\"); }",
        "plain()",
        false,
    ),
    place(
        "generator before yield",
        "function* early(): Generator<number> { console.log(\"in\"); $ yield 1; }\n\
         function earlyAll(): void { for (const x of early()) { console.log(\"got\", x); } console.log(\"all\"); }",
        "earlyAll()",
        false,
    ),
    place(
        "generator after yield",
        "function* late(): Generator<number> { yield 1; $ yield 2; }\n\
         function lateAll(): void { for (const x of late()) { console.log(\"got\", x); } console.log(\"all\"); }",
        "lateAll()",
        false,
    ),
    place(
        "generator by next",
        "function* step(): Generator<number> { yield 1; $ yield 2; }\n\
         function stepAll(): void { const g = step(); g.next(); console.log(\"one\"); g.next(); console.log(\"two\"); }",
        "stepAll()",
        false,
    ),
    place(
        "map callback",
        "function mapped(): void { console.log([1, 2].map((x) => { $ return x; }).length); }",
        "mapped()",
        false,
    ),
    place(
        "sort callback",
        "function sorted(): void { console.log([2, 1].sort((x, y) => { $ return x - y; }).length); }",
        "sorted()",
        false,
    ),
    place(
        "constructor",
        "class Made { n: number = 1; constructor() { console.log(\"in\"); $ this.n = 2; } }\n\
         function make(): void { console.log(new Made().n); }",
        "make()",
        false,
    ),
    place(
        "async before await",
        "async function soon(): Promise<void> { console.log(\"in\"); $ await null; }",
        "soon()",
        true,
    ),
    place(
        "async after await",
        "async function later(): Promise<void> { await null; console.log(\"in\"); $ console.log(\"on\"); }",
        "later()",
        true,
    ),
    place(
        "then callback",
        "function chained(): Promise<void> { return Promise.resolve(1).then((n) => { console.log(\"in\", n); $ console.log(\"on\"); }); }",
        "chained()",
        true,
    ),
    place(
        "async generator before yield",
        "async function* first(): AsyncGenerator<number> { $ yield 1; }\n\
         async function firstAll(): Promise<void> { for await (const x of first()) { console.log(\"got\", x); } console.log(\"all\"); }",
        "firstAll()",
        true,
    ),
    place(
        "async generator after yield",
        "async function* second(): AsyncGenerator<number> { yield 1; $ yield 2; }\n\
         async function secondAll(): Promise<void> { for await (const x of second()) { console.log(\"got\", x); } console.log(\"all\"); }",
        "secondAll()",
        true,
    ),
];

/// Who takes the error, by what the program then has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takers {
    /// Nobody, or a promise's handler: no `try` in the program.
    Promise,
    /// `finally`, which lets it on or leaves the loop: no `catch`.
    Finally,
    Catch,
}

const TAKERS: &[Takers] = &[Takers::Promise, Takers::Finally, Takers::Catch];

/// `(name, code)`: `$` is the call that throws, awaited in an async function where it gives a
/// promise.
const NOBODY: &[(&str, &str)] = &[("nobody", "$ console.log(\"after\");")];
const FINALLY: &[(&str, &str)] = &[
    (
        "finally",
        "try { $ console.log(\"after\"); } finally { console.log(\"finally\"); }",
    ),
    (
        "finally with break",
        "for (let i = 0; i < 2; i++) { try { $ console.log(\"after\"); } finally { console.log(\"finally\", i); break; } }\n  console.log(\"out\");",
    ),
];
const CATCH: &[(&str, &str)] = &[
    (
        "catch",
        "try { $ console.log(\"after\"); } catch (e) { console.log(\"caught\", String(e)); }",
    ),
    (
        "catch and finally",
        "try { $ console.log(\"after\"); } catch (e) { console.log(\"caught\", String(e)); } finally { console.log(\"finally\"); }",
    ),
];
/// The handlers of a promise, `$`.
const HANDLERS: &[(&str, &str)] = &[
    (
        "then",
        "$.then(() => console.log(\"ok\"), (e) => console.log(\"bad\", String(e)));",
    ),
    (
        "promise catch",
        "$.catch((e) => console.log(\"handler\", String(e)));",
    ),
    (
        "allSettled",
        "Promise.allSettled([$]).then((r) => console.log(r[0].status));",
    ),
];

pub struct Program {
    what: &'static What,
    takers: Takers,
    /// The names of its cases.
    pub cases: Vec<String>,
    /// `$` stands for the statement that throws.
    source: String,
}

impl Program {
    fn new(what: &'static What, takers: Takers) -> Program {
        let mut p = Program {
            what,
            takers,
            cases: vec![],
            source: format!("const which = process.env.CASE ?? \"\";\n{}\n", what.decls),
        };
        for w in WHERES {
            p.source.push_str(w.decl);
            p.source.push('\n');
        }
        let blocks = match takers {
            Takers::Promise => NOBODY,
            Takers::Finally => FINALLY,
            Takers::Catch => CATCH,
        };
        for &(taker, code) in blocks {
            p.case("module", taker, code);
            for w in WHERES {
                let code = if w.is_async {
                    let body = code.replace('$', &format!("await {};", w.call));
                    format!("(async () => {{ {body} }})();")
                } else {
                    code.replace('$', &format!("{};", w.call))
                };
                p.case(w.name, taker, &code);
            }
        }
        if takers == Takers::Promise {
            for &(taker, code) in HANDLERS {
                for w in WHERES {
                    let promise = if w.is_async {
                        w.call.to_string()
                    } else {
                        format!("(async () => {{ {}; }})()", w.call)
                    };
                    p.case(w.name, taker, &code.replace('$', &promise));
                }
            }
        }
        p
    }

    fn case(&mut self, place: &str, taker: &str, code: &str) {
        let name = format!("{place}, {taker}");
        let _ = writeln!(self.source, "if (which === \"{name}\") {{\n  {code}\n}}");
        self.cases.push(name);
    }

    /// The program for Velt, with a `try … catch` that never runs when `spare`.
    pub fn velt(&self, spare: bool) -> String {
        self.text(self.what.stmt, spare)
    }

    pub fn node(&self) -> String {
        self.text(self.what.node.unwrap_or(self.what.stmt), false)
    }

    fn text(&self, stmt: &str, spare: bool) -> String {
        let mut s = self.source.clone();
        if spare {
            s.push_str("if (which === \"never\") {\n  try { $ } catch (e) { console.log(\"spare\", String(e)); }\n}\n");
        }
        s.replace('$', stmt)
    }

    /// `missing method, Finally`.
    pub fn name(&self) -> String {
        format!("{}, {:?}", self.what.name, self.takers)
    }
}

/// The programs of the error named `what`.
pub fn programs(what: &str) -> Vec<Program> {
    (WHATS.iter().filter(|w| w.name == what))
        .flat_map(|w| TAKERS.iter().map(move |&t| Program::new(w, t)))
        .collect()
}
