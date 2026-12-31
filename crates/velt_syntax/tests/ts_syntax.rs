//! Newer TypeScript syntax: `satisfies`, `let x!: T`, `const` type parameters, tuple labels,
//! several declarators, `declare` fields, `readonly` array types, type predicates, method
//! signatures in object types and methods in object literals.

mod common;

use common::*;

fn var(item: &Item) -> &VarDecl {
    match &item.kind {
        ItemKind::Var(v) => v,
        k => panic!("expected a variable, got {k:?}"),
    }
}

fn alias_ty(m: &Module, i: usize) -> String {
    match &m.items[i].kind {
        ItemKind::TypeAlias(a) => ty(&a.ty),
        k => panic!("expected a type alias, got {k:?}"),
    }
}

#[test]
fn satisfies_is_a_call_of_the_prelude_function() {
    let e = expr("x = { a: 1 } satisfies T");
    let ExprKind::Assign { value, .. } = &e.kind else {
        panic!("expected an assignment")
    };
    let ExprKind::Call {
        callee, type_args, ..
    } = &value.kind
    else {
        panic!("expected a call, got {:?}", value.kind)
    };
    assert!(
        matches!(&callee.kind, ExprKind::Ident(i) if i.name == velt_common::std_hook!(satisfies))
    );
    assert_eq!(ty(&type_args[0]), "T");
}

#[test]
fn several_declarators_and_definite_assignment() {
    let m = parse_ok("export let a: number, b = 2, c!: string;");
    assert_eq!(m.items.len(), 3);
    assert!(m.items.iter().all(|i| i.exported));
    assert_eq!(ty(var(&m.items[2]).ty.as_ref().unwrap()), "string");
    let m = parse_ok("function f() { let i: number, j = 1; const k = 2, l = 3; }");
    assert_eq!(body(&m).len(), 4);
}

#[test]
fn const_type_parameters_and_tuple_labels() {
    let m = parse_ok("function f<T, const K>(x: K): T[] {} type W = [kind: string, b64: string];");
    let ItemKind::Function(f) = &m.items[0].kind else {
        panic!()
    };
    assert_eq!(f.sig.generics[1].name.name, "K");
    assert_eq!(alias_ty(&m, 1), "[string, string]");
}

#[test]
fn declare_fields() {
    let m = parse_ok("class E { declare readonly cause?: Error; }");
    let ItemKind::Class(c) = &m.items[0].kind else {
        panic!()
    };
    assert_eq!(c.fields[0].name.name, "cause");
    assert!(c.fields[0].readonly && c.fields[0].default.is_none());
    assert_eq!(
        errors("class E { declare x: number = 1; }"),
        vec!["initializers are not allowed in ambient contexts"]
    );
}

#[test]
fn readonly_array_and_tuple_types() {
    let m = parse_ok(
        "type A = readonly number[]; type B = readonly [string, number]; type C = readonly (readonly [string, V])[];",
    );
    assert_eq!(alias_ty(&m, 0), "ReadonlyArray<number>");
    assert_eq!(alias_ty(&m, 1), "[string, number]");
    assert_eq!(alias_ty(&m, 2), "ReadonlyArray<[string, V]>");
    let m = parse_ok(
        "type A = readonly [string, ...number[]]; type B = [string, ...number[]]; type C = readonly (readonly [V])[];",
    );
    let marked = |t: &TypeExpr| match &t.kind {
        TypeExprKind::Tuple { readonly, .. } => *readonly,
        k => panic!("not a tuple type: {k:?}"),
    };
    let alias = |i: usize| match &m.items[i].kind {
        ItemKind::TypeAlias(a) => a.ty.clone(),
        k => panic!("not an alias: {k:?}"),
    };
    assert!(marked(&alias(0)) && !marked(&alias(1)));
    let TypeExprKind::Named { args, .. } = alias(2).kind else {
        panic!("not a read-only array");
    };
    assert!(marked(&args[0]));
    assert_eq!(
        errors("type R = readonly string;"),
        vec!["'readonly' type modifier is only permitted on array and tuple literal types"]
    );
}

#[test]
fn type_predicates() {
    let m = parse_ok(
        "function a(x: unknown): x is Foo { return true; } function b(x: number): asserts x is Foo {} function c(x: number): asserts x {} type F = (x: unknown) => x is Foo;",
    );
    let rets: Vec<String> = m.items[..3]
        .iter()
        .map(|i| match &i.kind {
            ItemKind::Function(f) => ty(f.sig.ret.as_ref().unwrap()),
            _ => panic!(),
        })
        .collect();
    assert_eq!(rets, vec!["x is Foo", "asserts x is Foo", "asserts x"]);
    assert_eq!(alias_ty(&m, 3), "fn(unknown) => x is Foo");
    parse_ok("const g = (n: Node | null): n is Element => n !== null;");
}

#[test]
fn method_signatures_in_object_types_and_optional_interface_methods() {
    let m = parse_ok(
        "type S = { stop(): void; size(n: number): number; label?(p: string): string }; interface H { q?(s: string): string | null; run(x: number): number }",
    );
    assert_eq!(
        alias_ty(&m, 0),
        "{stop: fn() => void; size: fn(number) => number; label: (fn(string) => string | undefined)}"
    );
    let ItemKind::Interface(i) = &m.items[1].kind else {
        panic!()
    };
    assert_eq!(i.fields[0].name.name, "q");
    assert!(i.fields[0].optional);
    assert_eq!(i.methods[0].sig.name.name, "run");
}

#[test]
fn generic_method_signatures_are_fields_of_generic_function_type() {
    let m = parse_ok("type G = { run<T>(f: () => T): T | undefined; stop(): void };");
    assert_eq!(
        alias_ty(&m, 0),
        "{run: <T>fn(fn() => T) => (T | undefined); stop: fn() => void}"
    );
    let m = parse_ok("interface I { wrap?<A>(a: A): A; name: string }");
    let ItemKind::Interface(i) = &m.items[0].kind else {
        panic!()
    };
    assert_eq!(i.fields[0].name.name, "wrap");
    assert!(i.fields[0].optional);
    assert_eq!(ty(&i.fields[0].ty), "(<A>fn(A) => A | undefined)");
}

#[test]
fn object_literal_generic_methods() {
    let e = expr("x = { match<R>(arms: Arms<R>): R { return arms.ok(); }, n: 1 }");
    let ExprKind::Assign { value, .. } = &e.kind else {
        panic!()
    };
    let ExprKind::Object(ps) = &value.kind else {
        panic!()
    };
    let ObjectProp::KeyValue(name, f) = &ps[0] else {
        panic!()
    };
    assert_eq!(name.name, "match");
    let ExprKind::Arrow { type_params, .. } = &f.kind else {
        panic!()
    };
    assert_eq!(type_params[0].name.name, "R");
}

#[test]
fn object_literal_async_generic_methods() {
    let e = expr("x = { async go<T>(x: T): Promise<T> { return x; } }");
    let ExprKind::Assign { value, .. } = &e.kind else {
        panic!()
    };
    let ExprKind::Object(ps) = &value.kind else {
        panic!()
    };
    let ObjectProp::KeyValue(name, f) = &ps[0] else {
        panic!()
    };
    assert_eq!(name.name, "go");
    let ExprKind::Arrow {
        type_params,
        is_async,
        ..
    } = &f.kind
    else {
        panic!()
    };
    assert_eq!(type_params[0].name.name, "T");
    assert!(is_async);
}

#[test]
fn optional_parameters_in_function_types() {
    let m = parse_ok("type F = (app: App, options?: Options) => void;");
    assert_eq!(alias_ty(&m, 0), "fn(App, (Options | undefined)) => void");
    let m = parse_ok("type F = (scoped?: any) => any[];");
    assert_eq!(alias_ty(&m, 0), "fn((any | undefined)) => any[]");
    assert_eq!(
        errors("type F = (a?: number, b: string) => void;"),
        ["a required parameter cannot follow an optional parameter"]
    );
    assert_eq!(
        errors("type F = (...a?: number[]) => void;"),
        ["a rest parameter cannot be optional"]
    );
}

#[test]
fn optional_and_rest_tuple_elements() {
    let m = parse_ok(
        "type A = [name: string, age: number]; type B = [platform?: P]; type C = [string, number?]; type D = readonly [Ref, ...A]; type E = [first: string, ...rest: number[]];",
    );
    assert_eq!(alias_ty(&m, 0), "[string, number]");
    assert_eq!(alias_ty(&m, 1), "[P?]");
    assert_eq!(alias_ty(&m, 2), "[string, number?]");
    assert_eq!(alias_ty(&m, 3), "[Ref, ...A]");
    assert_eq!(alias_ty(&m, 4), "[string, ...number[]]");
    assert_eq!(
        errors("type A = [x?: number, y: string];"),
        ["a required element cannot follow an optional element"]
    );
    assert_eq!(
        errors("type A = [...number[], x?: string];"),
        ["an optional element cannot follow a rest element"]
    );
    assert_eq!(
        errors("type A = [...x?: number[]];"),
        ["a tuple member cannot be both optional and rest"]
    );
}

#[test]
fn var_declarations() {
    let m = parse_ok("function f() { var r = 1, v = r == 1 ? r : 2; return v; }");
    let ItemKind::Function(f) = &m.items[0].kind else {
        panic!()
    };
    assert_eq!(f.body.stmts.len(), 3);
    let StmtKind::Var(v) = &f.body.stmts[1].kind else {
        panic!()
    };
    assert_eq!(v.kind, VarKind::Let);
    parse_ok("var top = 1; export var other = 2;");
    parse_ok("const g = () => { var x = 1; return x; };");
    parse_ok("const o = { m() { var x = 1; return x; } };");
    let nested = "`var` in a nested block, a loop or a `switch` is not supported yet";
    assert_eq!(
        errors("function f() { if (true) { var x = 1; } }"),
        [nested]
    );
    assert_eq!(errors("function f() { while (true) var x = 1; }"), [nested]);
    assert_eq!(
        errors("function f() { switch (1) { case 1: var x = 1; } }"),
        [nested]
    );
    assert_eq!(
        errors("function f() { for (var i = 0; i < 3; i++) {} }"),
        ["`var` in the head of a `for` loop is not supported yet"]
    );
}

#[test]
fn object_literal_methods_are_arrow_properties() {
    let e = expr("x = { get(obj, prop) { return 1; }, async load(n: number) { return n; } }");
    let ExprKind::Assign { value, .. } = &e.kind else {
        panic!()
    };
    let ExprKind::Object(ps) = &value.kind else {
        panic!()
    };
    for p in ps {
        let ObjectProp::KeyValue(_, v) = p else {
            panic!("expected a property, got {p:?}")
        };
        assert!(matches!(v.kind, ExprKind::Arrow { .. }));
    }
    assert!(errors("const o = { n: 1, m() { return this.n; } };").is_empty());
    assert!(errors("const o = { get v() { return 1; }, set v(x: number) {} };").is_empty());
    assert_eq!(
        errors("const o = { get v(x) { return 1; } };"),
        vec!["a getter cannot have parameters"]
    );
    assert_eq!(
        errors("const o = { set v() {} };"),
        vec!["a setter must have exactly one parameter"]
    );
}

#[test]
fn object_literal_accessors_are_calls_of_the_prelude_functions() {
    let e = expr("x = { get v(): number { return 1; }, set v(n: number) {} }");
    let ExprKind::Assign { value, .. } = &e.kind else {
        panic!("not an assignment: {e:?}");
    };
    let ExprKind::Object(ps) = &value.kind else {
        panic!()
    };
    let names: Vec<&str> = ps
        .iter()
        .map(|p| {
            let ObjectProp::KeyValue(k, v) = p else {
                panic!("expected a property, got {p:?}")
            };
            assert_eq!(k.name, "v");
            let ExprKind::Call { callee, args, .. } = &v.kind else {
                panic!("expected a call, got {v:?}")
            };
            assert!(matches!(args[0].kind, ExprKind::Arrow { .. }));
            match &callee.kind {
                ExprKind::Ident(f) => f.name.as_str(),
                k => panic!("expected a name, got {k:?}"),
            }
        })
        .collect();
    assert_eq!(names, [OBJECT_GET_FN, OBJECT_SET_FN]);
}

#[test]
fn computed_keys_are_spreads_of_the_prelude_function() {
    let e = expr("x = { a: 1, [o.tag]: 2, [\"b\"]: 3, [7]: 4 }");
    let ExprKind::Assign { value, .. } = &e.kind else {
        panic!("not an assignment: {e:?}");
    };
    let ExprKind::Object(props) = &value.kind else {
        panic!("not an object literal");
    };
    let ObjectProp::Spread(call) = &props[1] else {
        panic!("not a spread: {:?}", props[1]);
    };
    let ExprKind::Call { callee, args, .. } = &call.kind else {
        panic!("not a call");
    };
    assert!(matches!(&callee.kind, ExprKind::Ident(i) if i.name == COMPUTED_KEY_FN));
    assert_eq!(args.len(), 2);
    assert!(matches!(&props[2], ObjectProp::KeyValue(k, _) if k.name == "b"));
    assert!(matches!(&props[3], ObjectProp::KeyValue(k, _) if k.name == "7"));
    assert_eq!(
        errors("const o = { [a.b]() { return 1; } };"),
        vec!["a method name in an object literal must be a well-known symbol (`[Symbol.iterator]`) or a module constant (`[KEY]`), not an expression"]
    );
}

#[test]
fn an_accessor_of_an_object_literal_needs_a_key_the_compiler_knows() {
    let e = expr("x = { get [\"b\"]() { return 1; }, set [KEY](v) {}, get [E.A]() { return 2; } }");
    let ExprKind::Assign { value, .. } = &e.kind else {
        panic!("not an assignment: {e:?}");
    };
    let ExprKind::Object(props) = &value.kind else {
        panic!("not an object literal");
    };
    let names: Vec<&str> = (props.iter())
        .filter_map(|p| match p {
            ObjectProp::KeyValue(k, _) => Some(k.name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(names, ["b", "[KEY]", "[E.A]"]);
    // A key that is an expression: a spread of `computedKey(key, objectGet(…))`.
    let m = parse_ok("const o = { get [a + b]() { return 1; }, set [f()](v) {}, c: 1 };");
    let ItemKind::Var(v) = &m.items[0].kind else {
        panic!("not a constant");
    };
    let Some(ExprKind::Object(props)) = v.init.as_ref().map(|e| &e.kind) else {
        panic!("not an object literal");
    };
    let called = |e: &Expr| match &e.kind {
        ExprKind::Call { callee, args, .. } => match &callee.kind {
            ExprKind::Ident(f) => (f.name.clone(), args.clone()),
            _ => panic!("not a call by name"),
        },
        _ => panic!("not a call"),
    };
    for (p, f) in props.iter().zip([OBJECT_GET_FN, OBJECT_SET_FN]) {
        let ObjectProp::Spread(e) = p else {
            panic!("not a spread: {p:?}");
        };
        let (name, args) = called(e);
        assert_eq!((name.as_str(), args.len()), (COMPUTED_KEY_FN, 2));
        assert_eq!(called(&args[1]).0, f);
    }
    assert_eq!(
        errors("const o = { get [Symbol.toStringTag]() { return \"x\"; } };"),
        vec!["a getter or setter named by a well-known symbol is not supported in an object literal yet: declare a class with it"]
    );
    // Members named `get` and `set`.
    parse_ok("const o = { get: 1, set() {}, x: { get() { return 1; } } };");
}

#[test]
fn import_meta_and_dynamic_import() {
    let m = parse_ok("const u = import.meta.url;\nfunction f() { return import.meta; }");
    let last = m.items.last().expect("an item");
    let ItemKind::Var(v) = &last.kind else {
        panic!("not a constant: {last:?}");
    };
    assert!(matches!(&v.pattern.kind, PatternKind::Ident(n) if n.name == IMPORT_META));
    assert_eq!(parse_ok("const u = 1;").items.len(), 1);
    let none: Vec<String> = vec![];
    assert_eq!(
        errors("const u = typeof import.meta.url === \"string\" ? import.meta.url : \"\";"),
        none
    );
    assert_eq!(
        errors("const m = import(\"./m\");\nconst n = import(x).then((y) => y);"),
        vec![
            "dynamic `import()` is not supported",
            "dynamic `import()` is not supported"
        ]
    );
}

#[test]
fn declare_global_and_module_blocks() {
    let m = parse_ok(
        "declare global {\n  interface W { a: number }\n}\ndeclare module \"./m\" {\n  export interface O { b?: string }\n}",
    );
    let ItemKind::Augment(g) = &m.items[0].kind else {
        panic!("not an augmentation: {:?}", m.items[0]);
    };
    assert!(g.module.is_none());
    assert!(matches!(&g.items[0].kind, ItemKind::Interface(i) if i.name.name == "W"));
    let ItemKind::Augment(a) = &m.items[1].kind else {
        panic!("not an augmentation: {:?}", m.items[1]);
    };
    assert_eq!(a.module.as_ref().map(|(s, _)| s.as_str()), Some("./m"));
    assert!(a.items[0].exported);
    assert_eq!(
        errors("declare global {\n  var x: number;\n}"),
        vec!["a variable cannot be declared in `declare global` or `declare module` yet: only interfaces, which merge into the declaration they augment"]
    );
    assert_eq!(
        errors("declare module \"virtual:x\";"),
        vec!["a shorthand ambient module declaration (`declare module \"…\";`) is not supported: Velt types every module from its source"]
    );
}

#[test]
fn members_end_at_a_line_break() {
    // TypeScript's automatic semicolon insertion between interface and object type members.
    let none: Vec<String> = vec![];
    assert_eq!(
        errors(
            "interface I {\n  a: number\n  readonly b: string // c\n  m(x: number): string\n  n?(): void\n  get g(): number\n}\n\
             interface J {\n  [k: string]: number\n}\n\
             type O = {\n  a: number\n  m(): void\n  [k: string]: number\n};\n\
             class C {\n  a = 1\n  b: string = \"\"\n  m(): void {}\n}"
        ),
        none
    );
    // On one line, a separator is still needed.
    assert_eq!(errors("interface I { a: number b: string }").len(), 1);
}

#[test]
fn numeric_property_names_and_call_signatures() {
    let e = expr("x = { 7: 1, 0x10: 2 }");
    let ExprKind::Assign { value, .. } = &e.kind else {
        panic!("not an assignment: {e:?}");
    };
    let ExprKind::Object(props) = &value.kind else {
        panic!("not an object literal");
    };
    assert!(matches!(&props[0], ObjectProp::KeyValue(k, _) if k.name == "7"));
    assert!(matches!(&props[1], ObjectProp::KeyValue(k, _) if k.name == "16"));
    // Call and construct signatures are kept as written (sema gives them their type): in an
    // interface's `call_sigs`, in an object type's `Callable`.
    let m = parse_ok(
        "interface F {
  (x: number): string
}
type G = { <T>(x?: T): T; z: string };
interface H<T> extends B {
  (x: T): void
  y: number
  stop(): void
}
type P = { new (x: number): P; (y: string): P };",
    );
    let ItemKind::Interface(f) = &m.items[0].kind else {
        panic!("not an interface: {:?}", m.items[0]);
    };
    assert_eq!(f.call_sigs.len(), 1);
    assert!(!f.call_sigs[0].construct && f.call_sigs[0].sig.name.name.is_empty());
    assert_eq!(f.call_sigs[0].sig.params[0].name.name, "x");
    let ItemKind::TypeAlias(g) = &m.items[1].kind else {
        panic!("not a type alias: {:?}", m.items[1]);
    };
    let TypeExprKind::Callable { sigs, members } = &g.ty.kind else {
        panic!("not a callable object type: {:?}", g.ty);
    };
    assert_eq!(sigs[0].sig.generics.len(), 1);
    assert!(sigs[0].sig.params[0].optional);
    assert!(matches!(&members.kind, TypeExprKind::Object(fields) if fields.len() == 1));
    let ItemKind::Interface(h) = &m.items[2].kind else {
        panic!("not an interface: {:?}", m.items[2]);
    };
    assert_eq!(
        (h.call_sigs.len(), h.fields.len(), h.methods.len()),
        (1, 1, 1)
    );
    assert_eq!(h.extends.len(), 1);
    let ItemKind::TypeAlias(p) = &m.items[3].kind else {
        panic!("not a type alias: {:?}", m.items[3]);
    };
    assert!(matches!(
        &p.ty.kind,
        TypeExprKind::Callable { sigs, members }
            if sigs.len() == 2 && sigs[0].construct && !sigs[1].construct
                && matches!(&members.kind, TypeExprKind::Object(f) if f.is_empty())
    ));
    let none: Vec<String> = vec![];
    assert_eq!(
        errors("interface N { new: number }\nclass C { new(): C { return this; } }"),
        none
    );
}

#[test]
fn a_cast_to_a_union_with_a_number_literal_is_an_error() {
    let msg = "a cast to a union with a number literal member is ambiguous";
    assert_eq!(errors("const y = x as i32 | 1;"), vec![msg]);
    assert_eq!(errors("const y = x as number | -0.5;"), vec![msg]);
    let none: Vec<String> = vec![];
    assert_eq!(
        errors("const y = (x as i32) | 1;\nconst z = x as (i32 | 1);"),
        none
    );
    assert_eq!(errors("const y = x as \"a\" | \"b\";"), none);
}

#[test]
fn a_cast_takes_readonly_array_types() {
    let none: Vec<String> = vec![];
    assert_eq!(errors("const y = x as readonly string[];"), none);
    assert_eq!(errors("const y = x as readonly [A, B] | null;"), none);
    assert_eq!(
        errors("const y = x as readonly string[] | undefined;"),
        none
    );
}

#[test]
fn function_expressions_are_arrows() {
    let e = expr("x = async function name<T>(a: T, b) { return a; }");
    let ExprKind::Assign { value, .. } = &e.kind else {
        panic!()
    };
    let ExprKind::Arrow {
        type_params,
        params,
        is_async,
        body: ArrowBody::Block(_),
        ..
    } = &value.kind
    else {
        panic!("expected an arrow, got {:?}", value.kind)
    };
    assert_eq!((type_params.len(), params.len(), *is_async), (1, 2, true));
    assert_eq!(
        errors("const f = function () { return this; };"),
        vec!["'this' implicitly has type 'any' because it does not have a type annotation (TypeScript's TS2683)"]
    );
    // `this` in a class declared inside the function is the class's.
    assert!(errors("const f = function () { class C { m() { return this; } } };").is_empty());
    // One that names itself needs its parameters' types, and can't use `this`.
    assert!(errors("const f = function g(n: number): number { return g(n); };").is_empty());
    assert!(errors("const f = function g(g) { return g; };").is_empty());
    assert_eq!(
        errors("const f = function g(n) { return { g }; };"),
        vec!["a function expression that uses its own name (`g`) needs a written type on each of its parameters"]
    );
    for src in [
        "const o = { f: function g(n: number) { return this.v + g(n); } };",
        "const f = function g(this: T, n: number) { return this.v + g(n); };",
        "const o = { f: function* g() { yield this; g(); } };",
    ] {
        assert_eq!(
            errors(src),
            vec!["a function expression that uses `this` and its own name (`g`) is not supported yet"],
            "{src}"
        );
    }
    // A generator function expression's `this` is its own too.
    assert_eq!(
        errors("const g = function* () { yield this; };"),
        vec!["'this' implicitly has type 'any' because it does not have a type annotation (TypeScript's TS2683)"]
    );
    // As an object-literal property, TypeScript types `this` as the literal: the function
    // takes it as a method does (`object_literal_methods_take_this`).
    for src in [
        "const o = { v: 1, get: function () { return this.v; } };",
        "const o = { v: 1, get: async function () { return this.v; } };",
        "const o = { v: 1, g: function* () { yield this.v; } };",
    ] {
        assert!(errors(src).is_empty(), "{src}");
    }
    // Only the property's own value: a function expression nested in it is not one.
    assert_eq!(
        errors("const o = { v: [1].map(function () { return this; }) };"),
        vec!["'this' implicitly has type 'any' because it does not have a type annotation (TypeScript's TS2683)"]
    );
    // After `?` of a conditional.
    parse_ok(
        "const f = b ? function (x: number) { return x; } : function (x: number) { return -x; };",
    );
    parse_ok("const f = b ? async function () {} : function* () {};");
}

#[test]
fn this_parameters_and_the_this_type() {
    let m = parse_ok(
        "function f(this: void, x: number) {} type F = (this: Window, e: number) => void;",
    );
    let ItemKind::Function(f) = &m.items[0].kind else {
        panic!()
    };
    assert_eq!(f.sig.params.len(), 1);
    assert_eq!(alias_ty(&m, 1), "fn(number) => void");
    // The AST does not keep them: tools that print it back are told where the first one is.
    let src = "const g = 1; function f(x: number) {} type F = (this: void) => void;";
    let at = velt_syntax::first_this_param(src).expect("a `this` parameter");
    assert_eq!(&src[at.start as usize..at.end as usize], "this: void");
    assert_eq!(
        velt_syntax::first_this_param("const t = this; f(this);"),
        None
    );
    // A function whose body uses `this` keeps the type (the type checker passes the receiver).
    let m = parse_ok("function f(this: { n: number }) { return this.n; }");
    let ItemKind::Function(f) = &m.items[0].kind else {
        panic!()
    };
    assert!(f.sig.params.is_empty());
    assert!(f.sig.this_param.is_some());
    let m = parse_ok("function f(this: { n: number }, x: number) { return x; }");
    let ItemKind::Function(f) = &m.items[0].kind else {
        panic!()
    };
    assert!(f.sig.this_param.is_none());
    let m = parse_ok("const f = function (this: { n: number }) { return this.n; };");
    let ItemKind::Var(v) = &m.items[0].kind else {
        panic!()
    };
    let Some(ExprKind::Function(d)) = v.init.as_ref().map(|e| &e.kind) else {
        panic!()
    };
    assert!(d.sig.this_param.is_some());
    assert_eq!(
        errors("const f = function (this: { n: number }, x) { return this.n + x; };"),
        vec!["`this` in a generator, or in a function with overloads or parameters without a written type, that has a `this` parameter is not supported yet"]
    );
    assert_eq!(
        errors("const f = (this: number) => 1;"),
        vec!["an arrow function cannot have a 'this' parameter (TypeScript's TS2730)"]
    );
    let m = parse_ok("class C { m(): this { return this; } }");
    let ItemKind::Class(c) = &m.items[0].kind else {
        panic!()
    };
    assert_eq!(ty(c.methods[0].decl.sig.ret.as_ref().unwrap()), "this");
}

#[test]
fn namespaces_of_types() {
    let m = parse_ok(
        "export namespace Define {
  export type Prop<T> = { value: T };
  interface I { a: number }
}
declare namespace A.B {
  type X = number;
}
const namespace = 1;",
    );
    let ItemKind::Namespace(d) = &m.items[0].kind else {
        panic!("not a namespace: {:?}", m.items[0]);
    };
    assert!(m.items[0].exported && !d.declare);
    assert_eq!(d.name.name, "Define");
    assert!(m.items[0].exported);
    assert!(d.items[0].exported && !d.items[1].exported);
    assert!(matches!(&d.items[0].kind, ItemKind::TypeAlias(a) if a.name.name == "Prop"));
    assert!(matches!(&d.items[1].kind, ItemKind::Interface(i) if i.name.name == "I"));
    // `namespace A.B { … }` is `A` holding the exported `B`.
    let ItemKind::Namespace(a) = &m.items[1].kind else {
        panic!("not a namespace: {:?}", m.items[1]);
    };
    assert!(a.declare && a.name.name == "A" && a.items[0].exported);
    assert!(
        matches!(&a.items[0].kind, ItemKind::Namespace(b) if b.name.name == "B" && b.items.len() == 1)
    );
    // `namespace` stays an identifier elsewhere.
    assert!(matches!(&m.items[2].kind, ItemKind::Var(_)));
    assert_eq!(
        errors("namespace V {
  export const x = 1;
  export type T = number;
}"),
        vec!["variables in a namespace are not supported yet: a namespace may hold types, interfaces and namespaces"]
    );
}

#[test]
fn a_type_alias_may_end_at_a_closing_brace() {
    let m = parse_ok(
        "declare namespace D { type T = number; namespace E { type U = string } }
declare global { namespace G { type V = boolean } }
function f() { type W = number }",
    );
    let ItemKind::Namespace(d) = &m.items[0].kind else {
        panic!("not a namespace: {:?}", m.items[0]);
    };
    assert!(matches!(&d.items[1].kind, ItemKind::Namespace(e) if e.items.len() == 1));
    assert_eq!(m.items.len(), 3);
}

#[test]
fn catch_binding_annotations() {
    parse_ok("try { f(); } catch (e: unknown) { g(e); }");
    parse_ok("try { f(); } catch ({ message }: any) { g(message); }");
    let ts1196 =
        "a catch clause variable's type annotation must be `any` or `unknown` if specified";
    assert_eq!(errors("try { f(); } catch (e: Error) { g(e); }"), [ts1196]);
    assert_eq!(
        errors("try { f(); } catch (e: unknown[]) { g(e); }"),
        [ts1196]
    );
}

/// The names of the leading `this` parameters (`ast::METHOD_THIS`) of the members of the object
/// literal `x = { ... }`, and whether each has an empty span.
fn method_this_params(src: &str) -> Vec<(String, bool)> {
    let e = expr(src);
    let ExprKind::Assign { value, .. } = &e.kind else {
        panic!()
    };
    let ExprKind::Object(ps) = &value.kind else {
        panic!()
    };
    let mut out = vec![];
    for p in ps {
        let ObjectProp::KeyValue(k, v) = p else {
            continue;
        };
        let v = match &v.kind {
            ExprKind::Call { args, .. } => &args[0],
            _ => v,
        };
        let first = match &v.kind {
            ExprKind::Arrow { params, .. } => params.first().map(|p| p.name.clone()),
            ExprKind::Function(f) => f.sig.params.first().map(|p| p.name.clone()),
            _ => None,
        };
        if let Some(n) = first.filter(is_method_this) {
            out.push((k.name.clone(), n.span.lo == n.span.hi));
        }
    }
    out
}

#[test]
fn object_literal_methods_take_this() {
    let src = "x = { n: 1, a() { return this.n; }, b() { return 1; }, get c() { return this.n; }, \
               set c(v: number) { this.n = v; }, *d() { yield this.n; }, e: function () { return this.n; }, \
               f: () => this, g() { return () => this.n; }, h() { return { k() { return this; } }; } }";
    let names: Vec<String> = method_this_params(src)
        .into_iter()
        .map(|(n, empty)| {
            assert!(empty, "{n}");
            n
        })
        .collect();
    // `b` doesn't use `this`, `f` is an arrow (its `this` is the enclosing one), and `h`'s
    // `this` belongs to the nested literal's method.
    assert_eq!(names, ["a", "c", "c", "d", "e", "g"]);
    assert!(
        !errors("x = { get v(this) { return 1; } };").is_empty(),
        "a written parameter named `this` is no method's `this`"
    );
}

#[test]
fn const_type_parameters_are_marked() {
    let m = parse_ok("function f<const K extends string[], T, const U = T>(k: K): void {}");
    let ItemKind::Function(f) = &m.items[0].kind else {
        panic!()
    };
    let marked: Vec<(&str, bool)> = (f.sig.generics.iter())
        .map(|g| (g.name.name.as_str(), g.constant))
        .collect();
    assert_eq!(marked, [("K", true), ("T", false), ("U", true)]);
}
