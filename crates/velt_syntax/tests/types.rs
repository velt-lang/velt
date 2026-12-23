//! Type expressions.

mod common;

use common::*;

fn alias_ty(src: &str) -> String {
    let m = parse_ok(&format!("type T = {};", src));
    let ItemKind::TypeAlias(a) = &m.items[0].kind else {
        panic!()
    };
    ty(&a.ty)
}

#[test]
fn type_expressions() {
    assert_eq!(alias_ty("i64"), "i64");
    assert_eq!(alias_ty("fs.File"), "fs.File");
    assert_eq!(alias_ty("Map<string, i64>"), "Map<string, i64>");
    assert_eq!(
        alias_ty("Map<K, Array<Array<V>>>"),
        "Map<K, Array<Array<V>>>"
    );
    assert_eq!(alias_ty("i64[]"), "i64[]");
    assert_eq!(alias_ty("i64[][]"), "i64[][]");
    assert_eq!(alias_ty("[i64, string]"), "[i64, string]");
    assert_eq!(alias_ty("[]"), "[]");
    assert_eq!(
        alias_ty("(a: i64, b: string) => void"),
        "fn(i64, string) => void"
    );
    assert_eq!(alias_ty("() => i64"), "fn() => i64");
    assert_eq!(
        alias_ty("(i64) => (x: i64) => i64"),
        "fn(i64) => fn(i64) => i64"
    );
    assert_eq!(alias_ty("T | null"), "(T | null)");
    assert_eq!(alias_ty("| A | B | C"), "(A | B | C)");
    assert_eq!(alias_ty("(A | B)[]"), "(A | B)[]");
    assert_eq!(alias_ty("(i64)"), "i64");
    assert_eq!(alias_ty("void"), "void");
    assert_eq!(alias_ty("null"), "null");
    assert_eq!(
        alias_ty("Promise<Result<i64, string>>"),
        "Promise<Result<i64, string>>"
    );
    assert_eq!(alias_ty("(a: T) => void"), "fn(T) => void");
    // Number literal types may be negative, as in TypeScript.
    assert_eq!(alias_ty("-1"), "-1");
    assert_eq!(alias_ty("-1 | 0 | 1.5"), "(-1 | 0 | 1.5)");
}

#[test]
fn function_types_with_throws() {
    assert_eq!(
        alias_ty("(x: i64) => string throws E"),
        "fn(i64) => string throws E"
    );
    assert_eq!(
        alias_ty("(x: i64) => string throws A | B"),
        "fn(i64) => string throws (A | B)"
    );
    assert_eq!(
        alias_ty("() => Promise<void> throws E"),
        "fn() => Promise<void> throws E"
    );
    check(
        "(x: i64): i64 throws E => x",
        "(arrow (x: i64): i64 throws E x)",
    );
    check(
        "async (): Promise<void> throws E => {}",
        "(async arrow (): Promise<void> throws E {0 stmts})",
    );
}

#[test]
fn intersection_types() {
    assert_eq!(alias_ty("A & B"), "(A & B)");
    assert_eq!(alias_ty("A & B & { c: i64 }"), "(A & B & {c: i64})");
    // `&` binds tighter than `|`, and may lead like `|`.
    assert_eq!(alias_ty("A & B | C"), "((A & B) | C)");
    assert_eq!(alias_ty("A | B & C"), "(A | (B & C))");
    assert_eq!(alias_ty("(A | B) & C"), "((A | B) & C)");
    assert_eq!(alias_ty("& A & B"), "(A & B)");
    assert_eq!(alias_ty("(A & B)[]"), "(A & B)[]");
    assert_eq!(
        alias_ty("string & { __brand: \"Id\" }"),
        "(string & {__brand: \"Id\"})"
    );
    // As in TypeScript, `as` takes a whole type: `x as A & B` is an intersection.
    check("x as i64 & m", "(as x (i64 & m))");
    check("(x as i64) & m", "(& (paren (as x i64)) m)");
}

#[test]
fn indexed_access_types() {
    assert_eq!(alias_ty("T[\"k\"]"), "T[\"k\"]");
    assert_eq!(alias_ty("T[\"a\" | \"b\"]"), "T[(\"a\" | \"b\")]");
    assert_eq!(alias_ty("T[\"k\"][]"), "T[\"k\"][]");
    assert_eq!(alias_ty("A & B[\"k\"]"), "(A & B[\"k\"])");
    // Only string keys: `T[]` stays an array type.
    assert_eq!(alias_ty("T[]"), "T[]");
}

#[test]
fn weak_types() {
    // `weak` binds tighter than `|` and `&`, looser than `[]`, as `keyof` does.
    assert_eq!(alias_ty("weak Node | null"), "(weak Node | null)");
    assert_eq!(alias_ty("weak Node[] | null"), "(weak Node[] | null)");
    assert_eq!(alias_ty("weak Map<string, Node>"), "weak Map<string, Node>");
    assert_eq!(alias_ty("weak (A | B)"), "weak (A | B)");
    // Everywhere else `weak` is an ordinary name: a type, a type argument, an element type.
    assert_eq!(alias_ty("weak"), "weak");
    assert_eq!(alias_ty("weak | null"), "(weak | null)");
    assert_eq!(alias_ty("weak[]"), "weak[]");
    assert_eq!(alias_ty("Array<weak>"), "Array<weak>");
    assert_eq!(alias_ty("ns.weak"), "ns.weak");
    // In a cast: the operator, and a type named `weak`.
    check("x as weak T", "(as x weak T)");
    check("x as weak", "(as x weak)");
    // A type alias, a variable, a function, a property and a method named `weak`.
    for src in [
        "type weak = number;",
        "let weak = 1; weak = weak + 1;",
        "function weak(weak: weak): weak { return weak; }",
        "class A implements weak {}",
        "interface J extends weak { n: number }",
        "class C { weak: number = 1; weak2(): weak { return this.weak; } }",
        "class D { weak(): void {} }",
        "const o = { weak: 1 }; o.weak;",
        "interface I { weak: weak; }",
        "class N { parent: weak N | null = null; }",
        "let p: weak N | null = null;",
        // Without semicolons: a line break ends a type named `weak` (TypeScript's style too).
        "class C {\n  a: weak\n  b: number\n}",
        "interface I {\n  x: weak\n  y: weak\n}",
        "let x: weak\nshow(1)",
        "let v: weak\nv = 3",
        // A word that may follow a whole type.
        "const a = x as weak as { n: number };",
        "const b = x as weak satisfies T;",
        "function g(x: unknown): x is weak { return true; }",
    ] {
        parse_ok(src);
    }
}

#[test]
fn type_queries_and_keyof() {
    assert_eq!(alias_ty("typeof x"), "typeof x");
    assert_eq!(alias_ty("typeof cfg.port"), "typeof cfg.port");
    assert_eq!(alias_ty("ReturnType<typeof f>"), "ReturnType<typeof f>");
    assert_eq!(alias_ty("typeof a | null"), "(typeof a | null)");
    assert_eq!(alias_ty("typeof xs[]"), "typeof xs[]");
    assert_eq!(alias_ty("keyof typeof o"), "keyof typeof o");
    assert_eq!(alias_ty("keyof T | null"), "(keyof T | null)");
    // `keyof` binds looser than `[]`; a type named `keyof` stays a name.
    assert_eq!(alias_ty("keyof T[]"), "keyof T[]");
    assert_eq!(alias_ty("keyof"), "keyof");
    // In a cast too: `x as typeof y`, `k as keyof T`.
    check("x as typeof y", "(as x typeof y)");
    check("k as keyof T", "(as k keyof T)");
    // Not supported yet: reported, parsed as an empty query.
    assert_eq!(
        errors("type T = typeof import(\"./m\");"),
        ["`typeof import(...)` of a whole module is not supported yet (#936)"]
    );
    assert_eq!(
        errors("type T = typeof f<string>;"),
        ["type arguments after `typeof f` (an instantiation expression) are not supported yet (#936)"]
    );
}

#[test]
fn index_signatures() {
    assert_eq!(alias_ty("{ [key: string]: i64 }"), "{[string]: i64}");
    assert_eq!(
        alias_ty("{ readonly [k: string]: V[] }"),
        "{readonly [string]: V[]}"
    );
    assert_eq!(
        alias_ty("{ a: i64; [k: string]: i64, }"),
        "{a: i64; [string]: i64}"
    );
    // An interface with an index signature is an alias of the object type it spells out.
    let m = parse_ok("interface D<T> { readonly [key: string]: T; n?: T }");
    let ItemKind::TypeAlias(a) = &m.items[0].kind else {
        panic!("expected an alias")
    };
    assert_eq!(a.name.name, "D");
    assert_eq!(a.generics.len(), 1);
    assert_eq!(ty(&a.ty), "{n: (T | undefined); readonly [string]: T}");
    assert_eq!(
        errors("interface W { [k: string]: i64; size(): i64; }"),
        ["an interface with an index signature and methods is not supported yet (#937)"]
    );
    assert_eq!(
        errors("type T = { [k: string]: i64; [i: number]: i64 };"),
        ["more than one index signature in a type is not supported yet (#937)"]
    );
    assert_eq!(
        errors("type T = { [k: string]?: i64 };"),
        ["an index signature cannot be optional"]
    );
}

/// The function type alias `T` in `src`: (rest, type parameter count, construct).
fn fn_type_flags(src: &str) -> (bool, usize, bool) {
    let m = parse_ok(&format!("type T = {src};"));
    let ItemKind::TypeAlias(a) = &m.items[0].kind else {
        panic!("expected a type alias")
    };
    let (construct, t) = match &a.ty.kind {
        TypeExprKind::Construct { ty: t, .. } => (true, &**t),
        _ => (false, &a.ty),
    };
    let (n, t) = match &t.kind {
        TypeExprKind::GenericFunction { type_params, ty } => (type_params.len(), &**ty),
        _ => (0, t),
    };
    match &t.kind {
        TypeExprKind::Function { rest, .. } => (*rest, n, construct),
        k => panic!("expected a function type, got {k:?}"),
    }
}

#[test]
fn rest_generic_and_construct_function_types() {
    assert_eq!(
        fn_type_flags("(event: string, ...args: number[]) => void"),
        (true, 0, false)
    );
    assert_eq!(
        fn_type_flags("<T>(description: string) => Token<T>"),
        (false, 1, false)
    );
    assert_eq!(
        fn_type_flags("new (buffer: ArrayBuffer) => View"),
        (false, 0, true)
    );
    assert_eq!(
        fn_type_flags("new <T>(...xs: T[]) => Box<T>"),
        (true, 1, true)
    );
    assert_eq!(fn_type_flags("(a: A) => R"), (false, 0, false));
    assert_eq!(
        alias_ty("(e: string, ...xs: i64[]) => void"),
        "fn(string, i64[]) => void"
    );
    assert!(errors("type T = (...xs: i64[], y: i64) => void;")
        .iter()
        .any(|e| e.contains("a rest parameter must be the last parameter")));
}

#[test]
fn function_type_parameters_may_be_patterns() {
    assert_eq!(
        alias_ty("([a, b]: [i64, i64]) => i64"),
        "fn([i64, i64]) => i64"
    );
    assert_eq!(
        alias_ty("(x: string, { a, b: [c] }: P) => void"),
        "fn(string, P) => void"
    );
    // Without a `:`, `[`/`{` starts the parameter's type.
    assert_eq!(
        alias_ty("([i64, string]) => void"),
        "fn([i64, string]) => void"
    );
}

#[test]
fn conditional_types_nest_to_the_right() {
    assert_eq!(
        alias_ty("T extends string ? 1 : T extends number ? 2 : 3"),
        "(T extends string ? 1 : (T extends number ? 2 : 3))"
    );
    // The `extends` type has no conditional type of its own; unions bind tighter.
    assert_eq!(
        alias_ty("A | B extends C | D ? X : Y"),
        "((A | B) extends (C | D) ? X : Y)"
    );
    assert_eq!(
        alias_ty("[T] extends [never] ? 1 : 2"),
        "([T] extends [never] ? 1 : 2)"
    );
    assert_eq!(
        alias_ty("(x: T extends A ? B : C) => void"),
        "fn((T extends A ? B : C)) => void"
    );
}

#[test]
fn infer_in_patterns() {
    assert_eq!(
        alias_ty("T extends Box<infer V> | undefined ? V : never"),
        "(T extends (Box<infer V> | undefined) ? V : never)"
    );
    assert_eq!(
        alias_ty("T extends { a?: infer M } ? M : {}"),
        "(T extends {a: (infer M | undefined)} ? M : {})"
    );
    // `infer` alone is a type named `infer`.
    assert_eq!(alias_ty("infer"), "infer");
}

#[test]
fn mapped_types() {
    assert_eq!(
        alias_ty("{ [K in keyof T]: T[K] }"),
        "{[K in keyof T]: T[K]}"
    );
    assert_eq!(
        alias_ty("{ readonly [K in keyof T]-?: T[K] }"),
        "{+readonly [K in keyof T]-?: T[K]}"
    );
    assert_eq!(
        alias_ty("{ -readonly [K in Keys as `on${K}`]+?: () => void; }"),
        "{-readonly [K in Keys as `on${K}`]+?: fn() => void}"
    );
    // An index signature is not a mapped type.
    assert_eq!(alias_ty("{ [k: string]: i64 }"), "{[string]: i64}");
}

#[test]
fn template_literal_types() {
    assert_eq!(alias_ty("`plain`"), "`plain`");
    assert_eq!(alias_ty("`${infer F}${infer R}`"), "`${infer F}${infer R}`");
    assert_eq!(alias_ty("`model:${string & K}`"), "`model:${(string & K)}`");
}

#[test]
fn indexed_access_with_any_key() {
    assert_eq!(alias_ty("T[K]"), "T[K]");
    assert_eq!(alias_ty("T[number]"), "T[number]");
    assert_eq!(alias_ty("{ a: 1 }[keyof T]"), "{a: 1}[keyof T]");
    assert_eq!(alias_ty("T[K][]"), "T[K][]");
}

#[test]
fn a_parenthesized_function_type_is_no_parameter_list() {
    // As in TypeScript, `((` starts a parenthesized type even when `=>` follows its `)`: an
    // arrow returning a function type (sigx runtime-terminal `terminalMount`).
    check(
        "(a: any, o?: i64): (() => void) => {}",
        "(arrow (a: any, o: (i64 | undefined)): fn() => void {0 stmts})",
    );
    check(
        "(n: f64): ((x: f64) => f64) => (x: f64) => x * n",
        "(arrow (n: f64): fn(f64) => f64 (arrow (x: f64) (* x n)))",
    );
    assert_eq!(alias_ty("(() => void) | null"), "(fn() => void | null)");
    assert_eq!(alias_ty("(() => void)[]"), "fn() => void[]");
    assert_eq!(
        alias_ty("(cb: () => void) => void"),
        "fn(fn() => void) => void"
    );
}

/// The result type of arrow `src`.
fn arrow_ret(src: &str) -> String {
    let m = parse_ok(&format!("const f = {src};"));
    let ItemKind::Var(c) = &m.items[0].kind else {
        panic!()
    };
    let Some(init) = &c.init else { panic!() };
    let ExprKind::Arrow { ret: Some(t), .. } = &init.kind else {
        panic!("not an arrow with a result type")
    };
    ty(t)
}

/// In an arrow's result type, `(…) =>` is a type in parentheses and the arrow's own `=>`, except
/// where TypeScript sees a function type's parameters.
#[test]
fn arrow_result_types_in_parentheses() {
    assert_eq!(arrow_ret("(): (string[]) => x"), "string[]");
    assert_eq!(arrow_ret("(): (string | null) => x"), "(string | null)");
    assert_eq!(arrow_ret("(): A | (B[]) => x"), "(A | B[])");
    assert_eq!(arrow_ret("(): ((n: A) => B) => x"), "fn(A) => B");
    assert_eq!(arrow_ret("(): (n: A) => (B[]) => x"), "fn(A) => B[]");
    assert_eq!(arrow_ret("(): (n: A) => B => x"), "fn(A) => B");
    assert_eq!(arrow_ret("(): ({ a }: A) => B => x"), "fn(A) => B");
    assert_eq!(arrow_ret("(): () => B => x"), "fn() => B");
    assert_eq!(arrow_ret("(): (...a: A[]) => B => x"), "fn(A[]) => B");
    // An unnamed parameter's type, anywhere but at the end of the arrow's result type.
    assert_eq!(arrow_ret("(): ((A[]) => B) => x"), "fn(A[]) => B");
    assert_eq!(arrow_ret("(): Box<(A[]) => B> => x"), "Box<fn(A[]) => B>");
    assert_eq!(arrow_ret("(): A throws (E | F) => x"), "A");
}
