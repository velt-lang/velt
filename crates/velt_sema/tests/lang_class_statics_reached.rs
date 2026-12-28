//! `x.constructor` of an `any` makes the object of every class of the program, which answers for the
//! class's static members only where an `any` can reach it (`crate::static_tables`): a static
//! method that spawns what it is given is not called with anything because of it, so nothing the
//! program holds as an `any` goes to another task, and the program isn't checked again. The
//! process-wide round counter (`velt_sema::check_rounds`) counts, so this file has one test.

mod common;

use common::programs::ok_src;

const GENERIC: &str = r#"
class Host {
  constructor(public n: number) {}
  static async run<T>(body: (h: Host) => Promise<T>): Promise<T> { return await spawn(host<T>(body)); }
}
async function host<T>(body: (h: Host) => Promise<T>): Promise<T> {
  const h = new Host(1);
  const finished = spawn(async () => { try { return await body(h); } finally { console.log("done"); } });
  return await finished;
}
const start = (): Promise<void> => Host.run(async (h) => { await null; });
"#;

const PLAIN: &str = r#"
class Host {
  static async go(body: () => Promise<void>): Promise<void> { await spawn(work(body)); }
}
async function work(body: () => Promise<void>): Promise<void> { await body(); }
const start = (): Promise<void> => Host.go(async () => { await null; });
"#;

const MAIN: &str = r#"
class Other { z = 1; }
async function main() {
  let count = 0;
  const el: any = { press: async (): Promise<void> => { count += 1; } };
  await el.press();
  READ
  await start();
  console.log(count);
}
main();
"#;

const REACHED: &str = r#"
type Named = { name: string };
function rename(p: Named): void { p.name = "b"; }
class Counter { static made = 1; }
function main(): void {
  const o: any = { name: "a", more: 1 };
  VIEW
  const c: any = new Counter();
  console.log(READ);
}
main();
"#;

#[test]
fn a_class_no_any_reaches_is_called_by_the_program_alone() {
    let rounds = |host: &str, read: &str| {
        let before = velt_sema::check_rounds();
        ok_src(&format!("{host}{}", MAIN.replace("READ", read)));
        velt_sema::check_rounds() - before
    };
    for host in [GENERIC, PLAIN] {
        let plain = rounds(host, "const x: any = new Other();");
        for read in [
            "const x: any = new Other(); console.log(x.constructor === Other);",
            "const x: any = { a: 1 }; console.log(x.constructor === Object);",
            // A factory in a record of anything, as a registry of components has.
            "const reg: Record<string, any> = { o: () => new Other() }; const x: any = reg.o(); console.log(x.constructor === Other);",
        ] {
            assert_eq!(rounds(host, read), plain, "{host} {read}");
        }
    }

    // A class whose static member an object of it in an `any` gives: asked for right after the
    // bodies, so it starts no round of its own.
    let given = |view: &str, read: &str| {
        let before = velt_sema::check_rounds();
        ok_src(&(REACHED.replace("VIEW", view)).replace("READ", read));
        velt_sema::check_rounds() - before
    };
    let view = "rename(o);";
    assert_eq!(given(view, "c.constructor.made"), given(view, "c === o"));
    assert_eq!(given("", "c.constructor.made"), given("", "c === o"));

    // One only the local-async pass finds starts a round (`static_tables`): all of them, when
    // nothing asks before. Set in this process alone, which has no other test.
    std::env::set_var("VELT_STATICS_ROUND", "1");
    assert_eq!(given("", "c.constructor.made"), given("", "c === o") + 1);
}
