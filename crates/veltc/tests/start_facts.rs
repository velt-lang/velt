//! A check that starts from what the check before it ended with (velt_sema `start_facts`, #7066):
//! the rounds before the last are not made again where the facts stand, and the program and the
//! messages are those of a cold check whatever was edited.

mod no_window;
mod test_dir;

use std::path::Path;

/// What `velt build --emit vir` of a program gives: whether it succeeded, the VIR, the messages.
type Built = (bool, String, String);

/// Builds `src` as `main.velt` in `dir` with `env` set: with it the rounds of its check, and
/// whether that started from kept facts and stood by them.
fn build(dir: &Path, src: &str, env: &[(&str, &Path)]) -> (Built, usize, bool, bool) {
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir)
        .env("VELT_SEMA_TIMINGS", "1");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    let (timings, says): (Vec<&str>, Vec<&str>) =
        err.lines().partition(|l| l.starts_with("velt-sema"));
    let times = |l: &&str| l.rsplit_once(" x")?.1.trim().parse::<usize>().ok();
    let rounds = (timings.iter())
        .filter(|l| l.contains("  round: "))
        .filter_map(times)
        .sum();
    let marked = |what: &str| timings.iter().any(|l| l.contains(what));
    let started = marked("mark: started from kept facts");
    let stood = started && !marked("mark: kept facts did not stand");
    let vir = String::from_utf8_lossy(&out.stdout).into_owned();
    let built = (out.status.success(), vir, says.join("\n"));
    (built, rounds, started, stood)
}

/// The first round finds that `wrap`'s and `Task`'s functions throw a `Late`, that a `Dog` is seen as
/// a `Named`, and that `a` may be deleted.
const PROGRAM: &str = "interface Named { name: string; }
class Late extends Error { by = 2; }
class Dog { name = 'rex'; }
type Job = () => Promise<number>;
class Task {
  n: number = 0;
  last: Late | null = null;
  constructor(private job: Job) {}
  async run(): Promise<number> { return await this.job() + this.n; }
}
function wrap(j: Job): Job {
  return async () => { try { return await j(); } catch (e) { throw e; } };
}
function look(x: unknown): string { const n = x as Named; n.name = n.name + '!'; return n.name; }
function other(k: number): number { const twice = k * 2; return twice + 1; }
const d = new Dog();
console.log(look(d), d.name, other(1));
const t = new Task(wrap(async () => { if (other(2) > 4) throw new Late('x'); return 1; }));
t.run().catch(e => { console.log(e.message, 'caught here'); return 0; });
const o: any = { a: 1 };
delete o.a;
";

/// Checks the program, then `edits` of it, each cold and from the facts of the first: gives whether
/// each started from them and stood by them.
fn after(edits: &[(&str, &str)]) -> Vec<(bool, bool)> {
    let dir = test_dir::TestDir::new();
    let facts = dir.path().join("facts");
    let (first, cold_rounds, ..) = build(dir.path(), PROGRAM, &[("VELT_START_SAVE", &facts)]);
    assert!(first.0, "{}", first.2);
    assert!(cold_rounds > 1, "the program needs one round alone");
    let one = |(from, to): &(&str, &str)| {
        assert!(PROGRAM.contains(from), "{from}");
        let src = PROGRAM.replacen(from, to, 1);
        let (cold, cold_rounds, ..) = build(dir.path(), &src, &[]);
        let (kept, rounds, started, stood) =
            build(dir.path(), &src, &[("VELT_START_FROM", &facts)]);
        assert!(cold == kept, "{from} to {to}: {}\n{}", cold.2, kept.2);
        if stood {
            assert!(rounds < cold_rounds, "{from} to {to}: {rounds} rounds");
        }
        (started, stood)
    };
    edits.iter().map(one).collect()
}

#[test]
fn an_edit_that_says_nothing_new_starts_from_the_facts() {
    let edits = [
        ("class Late", "// A comment\n\nclass Late"),
        ("caught here", "taken there"),
        ("k * 2", "k * 3 - 1"),
        ("return twice + 1", "const one = 1; if (k > 3) { return twice; } return twice + one"),
        ("other(2) > 4", "other(2) > 5"),
        (
            "return await this.job()",
            "const l = this.last; let k = 0; if (l !== null && l.by > 2) { k = l.by; } return await this.job()",
        ),
        (
            "return await this.job()",
            "if (this.last === null) { return 0; } return await this.job()",
        ),
        ("return await this.job()", "this.last = null; return await this.job()"),
    ];
    let all = after(&edits);
    let same = [true, true, true, true, false, true, true, false];
    let stood: Vec<bool> = all.iter().map(|x| x.1).collect();
    assert_eq!(stood, same);
    assert!(all.iter().all(|x| x.0), "{all:?}");
}

#[test]
fn what_only_adds_starts_from_the_facts() {
    let edits = [
        ("function other", "function more(k: number): number { if (k > 9) throw new Late('k'); return k; }\nfunction other"),
        ("const d = new Dog();", "const d = new Dog();\nconsole.log(look(new Dog()));"),
        ("{ const twice = k * 2;", "{ const twice = k * 2; if (k > 99) throw new Late('k');"),
        // A write: a view of the object may be refused for it.
        ("const o: any", "d.name = 'max';\nconst o: any"),
        // What is caught now was thrown.
        ("{ return await this.job() + this.n; }", "{ try { return await this.job() + this.n; } catch (e) { return 1; } }"),
    ];
    let stood: Vec<bool> = after(&edits).iter().map(|x| x.1).collect();
    assert_eq!(stood, [true, true, true, false, false]);
}

#[test]
fn a_body_that_says_something_else_starts_cold_once_checked() {
    let edits = [
        // Nothing thrown any more, and something else thrown.
        ("if (other(2) > 4) throw new Late('x'); ", ""),
        (
            "return twice + 1",
            "if (k > 9) throw new Late('k'); return twice",
        ),
        ("delete o.a", "delete o.b"),
        ("n.name = n.name + '!'; ", ""),
        (
            "constructor(private job: Job) {}",
            "constructor(private job: Job) { this.n = 1; }",
        ),
        // An error.
        ("return twice + 1", "return twice + 'a'"),
    ];
    let all = after(&edits);
    assert!(all.iter().all(|x| *x == (true, false)), "{all:?}");
}

#[test]
fn what_stands_outside_the_bodies_starts_cold() {
    let edits = [
        ("n: number = 0", "n: number = 1"),
        ("other(k: number)", "other(k: number, l = 1)"),
        ("by = 2", "by = 3"),
        ("name = 'rex'", "name = 'rex'; age = 2"),
    ];
    let all = after(&edits);
    assert!(all.iter().all(|x| *x == (false, false)), "{all:?}");
}
