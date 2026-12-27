//! What asking for the class of a value (`x.constructor`) says of what crosses to another task.

mod common;

/// In a program with a `Proxy`, `x.constructor` asks a function of std's for what `x` is behind one.
/// All values so asked go into that one function, and none comes out at another's: a package that
/// keeps what it is given, and reads its class, sends nothing on the channel another package function
/// sends a class's name on. What a package does send is refused as before.
#[test]
fn asking_for_a_class_sends_nothing_across() {
    let checked = |uses: &str| {
        let l = common::programs::load_with_package(
            "import { channel } from \"velt/sync\";
             const jobs = channel<() => void>(4);
             const all = channel<any>(4);
             export class Part { done = false; draw(): void {} }
             export class Parts {
               #all: Part[] = [];
               add(p: Part): void {
                 if (p.done) { throw new Error(p.constructor.name); }
                 this.#all.push(p);
               }
             }
             export function later(o: any): void {
               const kind: any = o.constructor;
               const _ = jobs.trySend(() => { console.log(kind.name); });
             }
             export function give(o: any): void { const _ = all.trySend(o); }",
            &format!(
                "import {{ give, later, Part, Parts }} from \"./pack\";
                 class Shown extends Part {{
                   readonly #shown: () => void;
                   constructor(shown: () => void) {{ super(); this.#shown = shown; }}
                   override draw(): void {{ this.#shown(); }}
                 }}
                 function main(): void {{
                   const state = new Proxy({{ n: 1 }}, {{}});
                   let stage = 0;
                   const shown = new Shown(() => {{ stage += 1; }});
                   {uses}
                   shown.draw();
                   console.log(stage, state.n);
                 }}
                 main();"
            ),
        );
        let (_, d) = l.check();
        l.render(&d)
    };
    let keeps = "later({ a: 1 }); new Parts().add(shown);";
    assert_eq!(checked(keeps), "");
    for sends in ["give(shown);", "new Parts().add(shown); give({ shown });"] {
        let e = checked(sends);
        assert!(
            e.contains("changes `stage`") || e.contains("captured `stage`"),
            "{sends}: {e}"
        );
    }
}
