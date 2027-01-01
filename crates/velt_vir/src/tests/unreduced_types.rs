//! A type-level form sema didn't evaluate for the types it has in the program (#943): an error where
//! the program's code has a value of the type, and nothing where only an object type names it (#7066).

use super::std_src::check_src;

const MESSAGE: &str = "names a type-level form its call's type arguments don't evaluate";

fn messages(p: &velt_sema::hir::Program) -> Vec<String> {
    match crate::lower_checked(p, &crate::LowerOptions::default()) {
        Ok(_) => vec![],
        Err(errors) => errors.into_iter().map(|d| d.message).collect(),
    }
}

#[test]
fn a_value_of_an_unevaluated_type_is_an_error() {
    let mut p = check_src(
        "type Item<T> = T extends (infer U)[] ? U : T;\n\
         function first<T>(x: T): Item<T> { return (x as any)[0]; }\n\
         console.log(first([1]) + 1);\n",
    );
    assert_eq!(messages(&p), Vec::<String>::new());
    assert!(!p.type_ops.is_empty(), "the program has no such type");
    // As sema leaves a type it was never asked for at these arguments.
    p.type_ops.clear();
    let found = messages(&p);
    assert!(found.iter().any(|m| m.contains(MESSAGE)), "{found:?}");
}

#[test]
fn an_object_type_no_value_has_is_none() {
    // Its function is one of std's callbacks but for a parameter, whose third parameter is such a
    // form until a call says what it is.
    let p = check_src(
        "type Unused = { f: (a: number, b: number, c: string) => number };\n\
         console.log(\"x\");\n",
    );
    assert_eq!(messages(&p), Vec::<String>::new());
}

/// What a class's method needs is reduced where a value of the class is held as `any`, which
/// calls it by name: also what the field initializer of a class without a constructor needs.
#[test]
fn a_method_called_through_any_has_its_types() {
    let p = check_src(
        "function ask<U>(): bool { const answer: any = undefined as ([U] extends [string] ? undefined : null); return answer === undefined; }
         class Held<U> { readonly text: bool = ask<U>(); }
         class Cell<T> { asked(): bool { return new Held<T>().text; } get one(): bool { return new Held<T[]>().text; } }
         function cell<T>(v: T): any { return new Cell<T>(); }
         const c: any = new Cell<number>();
         console.log(c.asked(), c.one, cell(\"a\").asked());",
    );
    assert_eq!(messages(&p), Vec::<String>::new());
}

/// A type a method called by name could need, but that can't be evaluated at that instantiation, is
/// no error while no `any` holds a value of the class.
#[test]
fn a_method_no_any_calls_asks_for_nothing() {
    let src = |last: &str| {
        check_src(&format!(
            "function extend<T extends {{ id: number }}, S extends object>(t: T, s: S): T & S {{ return Object.assign(t, s) as (T & S); }}
             class Base<T extends object> {{
               constructor(private readonly value: T) {{}}
               all(): number {{ return Object.keys(extend({{ id: 1 }}, this.value)).length; }}
               plain(): number {{ return 1; }}
             }}
             class Other {{ x(): number {{ return 2; }} }}
             const o: any = new Other();
             {last}"
        ))
    };
    let p = src("const b = new Base<{ id: number }>({ id: 1 }); console.log(b.plain(), o.x());");
    assert_eq!(messages(&p), Vec::<String>::new());
    // One that is called is refused.
    let p = src("const b: any = new Base<{ id: number }>({ id: 1 }); console.log(b.all(), o.x());");
    let found = messages(&p);
    assert!(found.iter().any(|m| m.contains(MESSAGE)), "{found:?}");
}

/// A class whose method takes a name of `I`, used at `void`, which has none: nothing calls the method
/// there. Its objects are in no `any`, but the callback that takes one is.
const NOT_CALLED: &str = "interface Issue { field: string; says: string }
class Issues<I> {
  all: Issue[] = [];
  wrong(field: (keyof I) & string, says: string): void { this.all.push({ field: `${field}`, says }); }
}
type Options<I> = { check?: (input: I, issues: Issues<I>) => void; give: () => number };
class Answer<I> {
  options: Options<I>;
  constructor(options: Options<I>) { this.options = options; }
  run(input: I): number {
    const issues = new Issues<I>();
    this.options.check?.(input, issues);
    return issues.all.length > 0 ? 0 : this.options.give();
  }
}
function answer<I>(options: Options<I>): Answer<I> { return new Answer<I>(options); }
const all: any = { one: answer<void>({ give: () => 1 }) };
console.log(typeof all.one, Object.keys(all));
";

#[test]
fn a_method_nothing_calls_is_none_where_lowering_is_kept_for_a_reload() {
    let p = check_src(NOT_CALLED);
    assert_eq!(messages(&p), Vec::<String>::new());
    let opts = crate::LowerOptions {
        jit: true,
        ..Default::default()
    };
    if let Err(errors) = crate::KeptLowering::lower(Box::new(p), &opts) {
        panic!("{errors:?}");
    }
}
