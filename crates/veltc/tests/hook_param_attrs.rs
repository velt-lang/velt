//! A borrowed param is neither `readonly` nor `frozen` in a function that may run a hook of the
//! program on it (velt_vir param_attrs.rs, #4475): `${q}` of a `q: T` runs the class's
//! `toString`, which may write `this`, while sema infers `q` unchanged. The goldens
//! `lang/hook_writes_borrowed_param*.velt` check that such programs print what Node prints, but
//! whether a release build shows the stale read depends on what LLVM inlines; this checks the
//! attributes themselves, and that a program whose classes have no hook keeps them.

use veltc::cli::Emit;
use veltc::driver::{self, BuildOptions, Session};

/// The VIR (before `velt_opt`) of the program `src`, written to a fresh file.
fn vir(name: &str, src: &str) -> String {
    let dir = std::env::temp_dir().join(format!("velt-hook-param-attrs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join(format!("{name}.velt"));
    std::fs::write(&input, src).unwrap();
    let opts = BuildOptions {
        input,
        emit: Emit::Vir,
        ..Default::default()
    };
    let mut sess = Session::new();
    match driver::compile(&mut sess, &opts) {
        Ok(program) => program.to_string(),
        Err(e) => panic!("{e:?}\n{}", sess.render_diagnostics()),
    }
}

/// The printed params of the first function whose header contains `func` and `inst` (an
/// instance's type argument, or "" for any).
fn params<'v>(vir: &'v str, func: &str, inst: &str) -> Vec<&'v str> {
    let mut lines = vir.lines();
    lines
        .find(|l| l.starts_with("fn#") && l.contains(func) && l.contains(inst))
        .unwrap_or_else(|| panic!("no function {func} ({inst}) in\n{vir}"));
    lines
        .take_while(|l| l.trim_start().starts_with("param "))
        .collect()
}

fn attrs_free(ps: &[&str]) -> bool {
    ps.iter()
        .all(|p| !p.contains("readonly") && !p.contains("frozen"))
}

/// After `prelude`, a class `C` whose method `hook` writes `this.c` and returns `value`, a
/// converter `conv` of a `T`, and a caller that keeps `w.c` across the conversion of `q`.
fn program(prelude: &str, hook: &str, value: &str, conv: &str) -> String {
    format!(
        "
{prelude}
class Inner {{ s: string = \"a\"; }}
class C {{
  c: Inner = new Inner();
  xs: Inner[] = [new Inner(), new Inner()];
  {hook} {{ this.c = this.xs[0]; return {value}; }}
}}
function conv<T>(q: T): number {{ {conv} }}
function keeps(w: C, q: C): number {{ const x = w.c; conv(q); return x.s.length; }}
function main() {{
  const a = new C();
  const b = new C();
  console.log(keeps(a, b), a.c === a.xs[0]);
}}
"
    )
}

/// Node's `util.inspect.custom`, the key of the inspect hook `console.log` calls.
const CUSTOM: &str = "const custom = Symbol.for(\"nodejs.util.inspect.custom\");";

#[test]
fn params_a_hook_may_write_are_not_readonly() {
    let mut wrong = vec![];
    for (name, prelude, hook, value, conv) in [
        (
            "template",
            "",
            "toString(): string",
            "\"t\"",
            "return `${q}`.length;",
        ),
        (
            "string_call",
            "",
            "toString(): string",
            "\"s\"",
            "return String(q).length;",
        ),
        (
            "concat",
            "",
            "toString(): string",
            "\"c\"",
            "return (\"\" + q).length;",
        ),
        (
            "number_call",
            "",
            "valueOf(): number",
            "5",
            "return Number(q);",
        ),
        (
            "loose_eq",
            "",
            "valueOf(): number",
            "5",
            "return q == (5 as unknown) ? 1 : 0;",
        ),
        (
            "json",
            "",
            "toJSON(): string",
            "\"j\"",
            "return JSON.stringify(q).length;",
        ),
        (
            "inspect",
            CUSTOM,
            "[custom](): string",
            "\"i\"",
            "console.log(q); return 1;",
        ),
    ] {
        let src = program(prelude, hook, value, conv);
        let v = vir(name, &src);
        let conv = params(&v, "conv", "C");
        if !attrs_free(&conv) {
            wrong.push(format!("{name}: conv's params {conv:?}"));
        }
        // `keeps(w, q)`: `q` is written through the hook, and `w` may be the same object unless
        // sema infers `q` modified (`noalias`: the exclusivity check keeps `w` apart then).
        let keeps = params(&v, "keeps", "");
        let apart = keeps.get(1).is_some_and(|q| q.contains("noalias"));
        let checked = if apart { &keeps[1..] } else { &keeps[..] };
        if !attrs_free(checked) {
            wrong.push(format!("{name}: keeps' params {keeps:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A class `C` with a number `n` (implementing `HasN`), the classes `decls` (one of them `D`,
/// with a hook that writes through `this`), a converter of a `D`, and `reads(w: W, q: D)`, which
/// reads `w.n` around the conversion of `q`: `main` passes it `arg` (`d`'s object, as an argument: a local alias of it
/// would make `main` pass two aliases, which drops the attributes all the same).
fn reach_program(decls: &str, w: &str, arg: &str) -> String {
    format!(
        "
interface HasN {{ get(): number; }}
class C implements HasN {{ n: number = 0; get(): number {{ return this.n; }} }}
{decls}
function conv<T>(q: T): number {{ return `${{q}}`.length; }}
function reads(w: {w}, q: D): number {{
  let s = 0;
  for (let i = 0; i < 3; i++) {{ s += w.n; conv(q); }}
  return s + w.n;
}}
function main() {{
  const d = new D();
  console.log(reads({arg}, d));
}}
"
    )
}

#[test]
fn params_a_hook_may_write_below_its_this_are_not_readonly() {
    // The hook writes an object it reaches through `this`, which `w` may point to.
    let mut wrong = vec![];
    for (name, decls, w, arg) in [
        (
            "field",
            "class D { other: C = new C(); toString(): string { this.other.n++; return \"d\"; } }",
            "C",
            "d.other",
        ),
        (
            "array_element",
            "class D { xs: C[] = [new C()]; toString(): string { this.xs[0].n++; return \"d\"; } }",
            "C",
            "d.xs[0]",
        ),
        (
            "two_levels",
            "class M { c: C = new C(); }
class D { m: M = new M(); toString(): string { this.m.c.n++; return \"d\"; } }",
            "C",
            "d.m.c",
        ),
        (
            "generic_argument",
            "class Box<T> { v: T; constructor(v: T) { this.v = v; } }
class D { b: Box<C> = new Box(new C()); toString(): string { this.b.v.n++; return \"d\"; } }",
            "C",
            "d.b.v",
        ),
        (
            // The field is typed as a base; the object may be of a subclass, `w`'s class.
            "subclass_of_field",
            "class B { n: number = 0; }
class E extends B { k: number = 0; }
class D { other: B = new E(); toString(): string { this.other.n++; return \"d\"; } }",
            "E",
            "new E()",
        ),
        (
            // A function value in a field may write what it is given (here an `F`, no field's
            // class), whoever calls it.
            "function_value",
            "class F { n: number = 0; }
class D { other: C = new C(); cb: (f: F) => number = (f) => { f.n++; return 1; };
  toString(): string { this.other.n++; return \"d\"; } }",
            "F",
            "new F()",
        ),
        (
            // An interface in a writer's field holds the classes that implement it (`C` here).
            "interface",
            "class M { k: number = 0; }
class D { m: M = new M(); src: HasN = new C(); toString(): string { this.m.k++; return \"d\"; } }",
            "C",
            "new C()",
        ),
    ] {
        let src = reach_program(decls, w, arg);
        let v = vir(&format!("reach_{name}"), &src);
        let reads = params(&v, "reads", "");
        if !reads.first().is_some_and(|p| attrs_free(&[p])) {
            wrong.push(format!("{name}: reads' params {reads:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn params_a_generic_hook_may_write_are_not_readonly() {
    // A generic writer's hook writes the object of its type argument: `W<C>`'s `v: T` is a `C`,
    // which `f`'s `w` may point to. `decls` declares `W` (and what it needs), `q` is `f`'s `W`
    // instance, `make` builds one, `arg` is the `C` inside it.
    let mut wrong = vec![];
    for (name, decls, q, make, arg) in [
        (
            "field",
            "class W<T extends HasN> { v: T; constructor(v: T) { this.v = v; }
  toString(): string { this.v.n = this.v.n + 1; return \"w\"; } }",
            "W<C>",
            "new W<C>(new C())",
            "d.v",
        ),
        (
            "interface_method",
            "interface Inc { inc(): void; }
class C2 implements Inc { n: number = 0; inc(): void { this.n = this.n + 1; } }
class W<T extends Inc> { v: T; constructor(v: T) { this.v = v; }
  toString(): string { this.v.inc(); return \"w\"; } }",
            "W<C2>",
            "new W<C2>(new C2())",
            "d.v",
        ),
        (
            "two_levels",
            "class Inner<T extends HasN> { x: T; constructor(x: T) { this.x = x; } }
class W<T extends HasN> { v: Inner<T>; constructor(v: T) { this.v = new Inner<T>(v); }
  toString(): string { this.v.x.n++; return \"w\"; } }",
            "W<C>",
            "new W<C>(new C())",
            "d.v.x",
        ),
        (
            "generic_base",
            "class G<T extends HasN> { v: T; constructor(v: T) { this.v = v; }
  toString(): string { this.v.n++; return \"g\"; } }
class W extends G<C> { constructor() { super(new C()); } }",
            "W",
            "new W()",
            "d.v",
        ),
    ] {
        let w = if name == "interface_method" {
            "C2"
        } else {
            "C"
        };
        let src = format!(
            "
interface HasN {{ n: number; }}
class C implements HasN {{ n: number = 0; }}
{decls}
function conv<T>(q: T): number {{ return `${{q}}`.length; }}
function f(w: {w}, q: {q}): number {{
  let s = 0;
  for (let i = 0; i < 3; i++) {{ s = s + w.n; conv(q); }}
  return s;
}}
function main() {{
  const d = {make};
  console.log(f({arg}, d));
}}
"
        );
        let v = vir(&format!("generic_{name}"), &src);
        let f = params(&v, "_V1f(", "");
        if !f.first().is_some_and(|p| attrs_free(&[p])) {
            wrong.push(format!("{name}: f's params {f:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn params_of_classes_a_hook_does_not_reach_stay_readonly() {
    // The hook writes `this.other`, a `C` (or reaches, through an interface, a `C` that
    // implements it); `reads` reads an `F`, which no hook reaches (it has the interface's methods,
    // but does not implement it).
    for (name, decls) in [
        (
            "class",
            "class F { n: number = 0; }
class D { other: C = new C(); toString(): string { this.other.n++; return \"d\"; } }",
        ),
        (
            // A function value in the writer's field that writes nothing: it stands for no class.
            "function_value",
            "class F { n: number = 0; }
class D { other: C = new C(); cb: (f: F) => number = (f) => f.n;
  toString(): string { this.other.n++; return \"d\"; } }",
        ),
        (
            "interface",
            "class F { n: number = 0; get(): number { return this.n; } }
class M { k: number = 0; }
class D { m: M = new M(); src: HasN = new C(); toString(): string { this.m.k++; return \"d\"; } }",
        ),
        (
            // The writer holds a `Box<C>`; the program's other instance, `Box<F>`, is not
            // reached through it.
            "other_instance",
            "class F { n: number = 0; }
class Box<T> { v: T; constructor(v: T) { this.v = v; } }
function boxF(): Box<F> { return new Box<F>(new F()); }
class D { b: Box<C> = new Box<C>(new C()); toString(): string { this.b.v.n++; return \"d\"; } }",
        ),
    ] {
        let src = reach_program(decls, "F", "new F()");
        let v = vir(&format!("reach_none_{name}"), &src);
        let reads = params(&v, "reads", "");
        assert!(reads[0].contains("readonly"), "{name}: {reads:?}");
    }
}

#[test]
fn params_typed_as_a_base_or_subclass_of_a_writing_hook_are_not_readonly() {
    // The hook is declared by a subclass, the params typed as the base (#4494: `${q}` doesn't
    // call it through the base yet, but the attributes must not promise it can't); and the
    // hook declared by the base, the params typed as the subclass.
    let mut wrong = vec![];
    for (name, decls, w) in [
        (
            "hook_on_subclass",
            "class Plain { c: Inner = new Inner(); xs: Inner[] = [new Inner(), new Inner()]; }
class Sub extends Plain { toString(): string { this.c = this.xs[0]; return \"s\"; } }",
            "Plain",
        ),
        (
            "hook_on_base",
            "class Plain { c: Inner = new Inner(); xs: Inner[] = [new Inner(), new Inner()];
  toString(): string { this.c = this.xs[0]; return \"p\"; } }
class Sub extends Plain { k: number = 0; }",
            "Sub",
        ),
    ] {
        let src = format!(
            "
class Inner {{ s: string = \"a\"; }}
{decls}
function conv<T>(q: T): number {{ return `${{q}}`.length; }}
function keeps(w: {w}, q: {w}): number {{ const x = w.c; conv(q); return x.s.length; }}
function main() {{
  const a = new Sub();
  console.log(keeps(a, a));
}}
"
        );
        let v = vir(name, &src);
        let keeps = params(&v, "keeps", "");
        if !attrs_free(&keeps) {
            wrong.push(format!("{name}: keeps' params {keeps:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A class `Cb` holding a function value `cb` that `init` makes (it writes or reads its `x`), a
/// `toString` that calls it on `this`, and `body` in `g(w: Cb, q: Cb)` between reading `w.c` and
/// using it (the caller passes the same object twice).
fn fn_value_program(decls: &str, init: &str, body: &str) -> String {
    format!(
        "
class Inner {{ s: string = \"a\"; }}
{decls}
class Cb {{
  c: Inner = new Inner();
  xs: Inner[] = [new Inner(), new Inner()];
  cb: (x: Cb) => number = {init};
  toString(): string {{ this.cb(this); return \"c\"; }}
}}
function conv<T>(q: T): number {{ return `${{q}}`.length; }}
function g(w: Cb, q: Cb): number {{ const x = w.c; {body} return x.s.length; }}
function main() {{
  const a = new Cb();
  console.log(g(a, a));
}}
"
    )
}

#[test]
fn params_a_function_value_may_write_are_not_readonly() {
    // A function value writes its param, but a call through it does not raise the caller's
    // modes: `q` stays `Borrow`, and `w`, which may be the same object, unchanged (#4580).
    let mut wrong = vec![];
    for (name, decls, init, body) in [
        (
            "closure_in_hook",
            "",
            "(x) => { x.c = x.xs[0]; return 1; }",
            "conv(q);",
        ),
        (
            "closure_called",
            "",
            "(x) => { x.c = x.xs[0]; return 1; }",
            "q.cb(q);",
        ),
        (
            "named_function",
            "function setC(x: Cb): number { x.c = x.xs[0]; return 1; }",
            "setC",
            "q.cb(q);",
        ),
        (
            // The instance `setT<Cb>` behind the value writes a `Cb`. (Through `setC`: a write
            // of `x.c` in `setT` itself is not seen as one yet, #4593.)
            "generic_function",
            "function setC(x: Cb): number { x.c = x.xs[0]; return 1; }
function setT<T extends Cb>(x: T): number { return setC(x); }",
            "setT",
            "q.cb(q);",
        ),
    ] {
        let v = vir(
            &format!("fn_value_{name}"),
            &fn_value_program(decls, init, body),
        );
        let g = params(&v, "_V1g(", "");
        if !attrs_free(&g[..1]) {
            wrong.push(format!("{name}: g's params {g:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn params_a_function_value_typed_by_a_type_parameter_may_write_are_not_readonly() {
    // The function value's written param is a type parameter of a generic function or class
    // whose instance is not known where the value is made: it stands for its bound (`U extends
    // Inc`: the classes implementing `Inc`; `U extends C`: `C`), so `w` keeps no attribute.
    let common = "
interface Inc { inc(): void; }
class C implements Inc { n: number = 0; inc(): void { this.n = this.n + 1; } }
function f(w: C, q: C, h: H): number {
  let s = 0;
  for (let i = 0; i < 3; i++) { s = s + w.n; h.cb(q); }
  return s;
}
";
    let holder =
        "class H { cb: (x: C) => number; constructor(cb: (x: C) => number) { this.cb = cb; } }";
    let mut wrong = vec![];
    for (name, decls, made) in [
        (
            "closure_in_generic_function",
            "function mk<U extends Inc>(): (x: U) => number { return (x: U) => { x.inc(); return 1; }; }",
            "new H(mk<C>())",
        ),
        (
            "generic_function_value_in_generic",
            "function setC(x: C): number { x.inc(); return 1; }
function bumpT<T extends C>(x: T): number { return setC(x); }
function mk<U extends C>(): (x: U) => number { const cb: (x: U) => number = bumpT; return cb; }",
            "new H(mk<C>())",
        ),
        (
            "closure_in_generic_method",
            "class K<U extends Inc> { run(x: U): number { const cb = (y: U) => { y.inc(); return 1; }; return cb(x); } }
const k = new K<C>();",
            "new H((x: C) => k.run(x))",
        ),
    ] {
        let src = format!(
            "{common}{holder}\n{decls}\nfunction main() {{ const c = new C(); console.log(f(c, c, {made}), c.n); }}\n"
        );
        let v = vir(&format!("fn_value_param_{name}"), &src);
        let f = params(&v, "_V1f(", "");
        if !attrs_free(&f[..1]) {
            wrong.push(format!("{name}: f's params {f:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn params_function_values_only_read_stay_readonly() {
    // The function value reads its param: nothing it runs writes a `Cb`.
    let src = fn_value_program("", "(x) => x.c.s.length", "q.cb(q);");
    let v = vir("fn_value_reads", &src);
    let g = params(&v, "_V1g(", "");
    assert!(g[0].contains("readonly"), "{g:?}");
}

#[test]
fn params_of_classes_without_hooks_stay_readonly() {
    // The same conversions of a class without a hook: nothing the program declares can run. (The
    // last parameter is where the result goes.)
    let src = program("", "name(): string", "\"n\"", "return `${q}`.length;");
    let v = vir("no_hook", &src);
    let keeps = params(&v, "keeps", "");
    assert!(
        keeps[..2].iter().all(|p| p.contains("readonly")),
        "{keeps:?}"
    );
}

#[test]
fn params_of_classes_whose_hook_writes_nothing_stay_readonly() {
    // A `toString` that only reads `this` (as std's `RegExp.toString` does): no write to fear.
    let src = program("", "toString(): string", "\"r\"", "return `${q}`.length;")
        .replace("this.c = this.xs[0]; ", "");
    let v = vir("hook_reads", &src);
    let keeps = params(&v, "keeps", "");
    assert!(
        keeps[..2].iter().all(|p| p.contains("readonly")),
        "{keeps:?}"
    );
}

#[test]
fn params_of_functions_running_no_code_stay_readonly() {
    // A class with a hook, but a function that only reads it: it calls nothing unknown.
    let src = "
class Inner { s: string = \"a\"; }
class C {
  c: Inner = new Inner();
  xs: Inner[] = [new Inner(), new Inner()];
  toString(): string { this.c = this.xs[0]; return \"t\"; }
}
function reads(w: C, q: C): number { return w.c.s.length + q.c.s.length; }
function main() {
  const a = new C();
  const b = new C();
  console.log(reads(a, b), `${a}`);
}
";
    let v = vir("runs_no_code", src);
    let reads = params(&v, "reads", "");
    assert!(reads.iter().all(|p| p.contains("readonly")), "{reads:?}");
}
