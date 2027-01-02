//! What a lock's callback may run where a value ends whose class its own code doesn't tell
//! (module_state_finer.rs): of a type parameter it is what the program calls the function with, of an
//! object converted from an `any` one of the classes the program makes dynamic. A class whose
//! `[Symbol.dispose]()` uses module state refuses the callback then, and only then.

mod common;

use common::programs::{err_src, ok_src};

/// A generic class kept behind a lock, in a function that is generic itself.
const KEPT: &str = "class Kept<S> {
  all: Map<number, S> = new Map();
  last: S | null = null;
  put(s: S): void { this.last = s; this.all.set(1, s); }
  take(): S | null { const s = this.last; this.last = null; this.all.delete(1); return s; }
}
function through<S>(start: () => S): number {
  const kept = shared(new Mutex<Kept<S>>(new Kept<S>()));
  const first = start();
  kept.with((k) => { k.put(first); });
  const back = kept.with((k) => k.take());
  return back === null ? 0 : 1;
}";

fn program(declared: &str, run: &str) -> String {
    format!(
        "let ended = 0;
class Hold {{ n = 1; [Symbol.dispose](): void {{ ended += 1; }} }}
{KEPT}
{declared}
function main(): void {{
  const own = [new Hold()];
  {run}
  console.log(own.length, ended);
}}
main();
"
    )
}

fn refused(declared: &str, run: &str) {
    let e = err_src(&program(declared, run));
    assert!(
        e.contains("may use module state: it uses `ended`"),
        "{declared}\n{run}: {e}"
    );
}

/// What a type parameter stands for, by the calls: no class with a dispose, or nothing at all.
#[test]
fn a_type_parameter_is_what_the_function_is_called_with() {
    for (declared, run) in [
        ("", ""),
        ("", "through<number>(() => 1);"),
        ("", "through<{ sum: number }>(() => ({ sum: 1 }));"),
        ("type Plain = { a: string[] };", "through<Plain>(() => ({ a: [] })); through<string>(() => '');"),
        ("function outer<T>(x: T): number { return through<T[]>(() => [x]); }", "outer<number>(1);"),
        ("class Runs<T> { go(x: T): number { return through<T>(() => x); } }", "new Runs<string>().go('a');"),
        // One nobody calls with the class.
        ("function unused(): number { return 0; } function outer<T>(x: T): number { return through<T>(() => x); }", "unused();"),
    ] {
        ok_src(&program(declared, run));
    }
}

#[test]
fn a_type_parameter_that_is_such_a_class_is_refused() {
    for (declared, run) in [
        ("", "through<Hold>(() => new Hold());"),
        ("", "through<number>(() => 1); through<Hold[]>(() => [new Hold()]);"),
        ("type Box = { h: Hold | null };", "through<Box>(() => ({ h: new Hold() }));"),
        ("class Below extends Hold { m = 2; }", "through<Below>(() => new Below());"),
        ("class Above { a = 1; } class Under extends Above { h = new Hold(); }", "through<Above>(() => new Under());"),
        ("interface Has { size(): number } class Of implements Has { h = new Hold(); size(): number { return 1; } }", "through<Has>(() => new Of());"),
        ("function outer<T>(x: T): number { return through<T[]>(() => [x]); }", "outer<Hold>(new Hold());"),
        ("class Runs<T> { go(x: T): number { return through<T>(() => x); } }", "new Runs<Hold>().go(new Hold());"),
        ("class Runs<T> { go(x: T): number { return through<T>(() => x); } } class Mine extends Runs<Hold> {}", "new Mine().go(new Hold());"),
        ("interface Goes { go<T>(x: T): number } class Runs implements Goes { go<T>(x: T): number { return through<T>(() => x); } } function by(g: Goes): number { return g.go<Hold>(new Hold()); }", "by(new Runs());"),
        ("", "const f = through; f<Hold>(() => new Hold());"),
        ("function outer<T>(x: T): number { const f = (y: T): number => through<T>(() => y); return f(x); }", "outer<Hold>(new Hold());"),
        // In an `any`, and in what a function captured.
        ("", "through<any>(() => new Hold());"),
        ("", "through<unknown>(() => new Hold());"),
        ("", "through<{ x: unknown }>(() => ({ x: new Hold() }));"),
        ("function make(): () => number { const h = new Hold(); return () => h.n; }", "through<() => number>(make);"),
    ] {
        refused(declared, run);
    }
}

/// `given as P`: an object of a class the program makes dynamic, whatever its fields are called.
#[test]
fn a_converted_object_is_of_a_class_the_program_makes_dynamic() {
    let read = "type Book = { id: number; title: string };
class Shelf { all: Book[] = [{ id: 1, title: 'Emma' }]; }
const shelf = shared(new Mutex<Shelf>(new Shelf()));
function reading<P>(given: any): P { return given as P; }
function count(): number { return shelf.with((s): Book[] => [...s.all]).length; }
function empty(): void { shelf.with((s) => { s.all.length = 0; }); }";
    let other = "class Other { id = 2; title = ''; h = new Hold(); }";
    let literal = "reading<Book>({ id: 2, title: 'Persuasion' }); count(); empty();";
    ok_src(&program(read, literal));
    ok_src(&program(
        &format!("{read}\n{other}"),
        &format!("{literal} new Other();"),
    ));
    for given in [
        "new Other()",
        "[new Other()][0]",
        "JSON.parse('1') ?? new Other()",
    ] {
        refused(
            &format!("{read}\n{other}"),
            &format!("reading<Book>({given}); count(); empty();"),
        );
    }
    // Made dynamic elsewhere.
    for elsewhere in [
        "const a: any = new Other(); console.log(typeof a);",
        "const a: unknown[] = [new Other()]; console.log(a.length);",
        "const a: any = { of: new Other() }; console.log(typeof a);",
        "const a: any = () => new Other(); console.log(typeof a);",
    ] {
        refused(
            &format!("{read}\n{other}"),
            &format!("{literal} {elsewhere}"),
        );
    }
}

/// An object in an `any` whose type there says nothing of what it holds: its class is generic, and it is seen
/// as an interface or as the class above it.
#[test]
fn an_object_of_a_generic_class_holds_what_it_is_made_with() {
    let declared = "interface Any1 { size(): number }
interface Has<T> { get(): T }
class Of<T> implements Any1, Has<T> { constructor(private x: T) {} size(): number { return 1; } get(): T { return this.x; } }
class Above { a = 1; }
class Under<T> extends Above { constructor(public x: T) { super(); } }
function seen<T>(x: T): Any1 { return new Of<T>(x); }
function under<T>(x: T): Above { return new Under<T>(x); }
function had<T>(x: T): Has<T> { return new Of<T>(x); }
function end(x: unknown): void { const m = shared(new Mutex<unknown[]>([x])); m.with((b) => { b.length = 0; }); }";
    for made in ["seen", "under", "had"] {
        ok_src(&program(declared, &format!("end({made}(1));")));
        refused(declared, &format!("end({made}(new Hold()));"));
        refused(
            declared,
            &format!("end({made}(1)); end({made}({{ h: new Hold() }}));"),
        );
    }
    refused(
        declared,
        "const h: Has<Hold> = new Of<Hold>(new Hold()); end(h);",
    );
}

/// A method of a generic class whose types can't be for what an object of it is made with (`keyof
/// void`), and which nobody calls on that one: the closer look writes them out and says nothing of it.
#[test]
fn a_type_written_out_for_the_closer_look_alone_is_no_error() {
    let form = "class Form<I> {
  values: I[] = [];
  issue(name: (keyof I) & string): string { return `${name}`; }
  field<K extends keyof I>(name: K): { text: string; of: I[K][] } {
    return { text: `${name}`, of: this.values.map((v) => v[name]) };
  }
}";
    for run in [
        "const f = new Form<void>(); const g = new Form<string>(); console.log(f.values.length, g.values.length, through<number>(() => 1));",
        "const f = new Form<void>(); const g = new Form<{ a: number }>(); console.log(f.values.length, g.field('a').text, g.issue('a'));",
    ] {
        ok_src(&program(form, run));
    }
}
