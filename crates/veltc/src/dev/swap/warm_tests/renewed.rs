//! The kept check made again behind the running program (`driver::check_again`): a save after it goes by what the
//! version before it says, and each is the cold program still (`Differential`).

use std::sync::atomic::Ordering;

use super::differential::{write, Differential, Reload};

const PAGE: &str = "import { twice } from \"./more\";
class Signal {
  heard: (() => void)[] = [];
  constructor(private current: number) {}
  get value(): number { return this.current; }
  set value(next: number) { this.current = next; for (const h of this.heard) h(); }
}
type Row = { id: number; name: string };
const STEP = 2;
function page(start: number): () => string {
  const n = new Signal(start);
  const rows: Row[] = [{ id: 1, name: \"one\" }];
  const press = () => { n.value += 1; };
  return () => { press(); return `${n.value} ${rows.length} ${twice(n.value)}`; };
}
function main() {
  const p = page(3);
  for (let i = 0; i < 3; i++) console.log(p());
}
main();
";

const MORE: &str = "export function twice(n: number): number { return n * 2; }
";

fn start() -> Differential {
    Differential::start(&[("main.velt", PAGE), ("more.velt", MORE)]).expect("the program builds")
}

/// Why the last save asked the whole program.
fn asked(d: &Differential) -> Option<&'static str> {
    d.kept
        .as_ref()
        .expect("a kept check")
        .not_within_its_functions()
}

/// Each save on top of the one before: what is new in one is known to the next, once the check is made again.
#[test]
fn what_one_save_says_the_next_ones_know() {
    let mut d = start();
    let mut now = PAGE.to_string();
    let mut save = |d: &mut Differential, from: &str, to: &str| {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        let reloaded = d.reload(&[("main.velt", &now)]);
        assert!(matches!(reloaded, Reload::Warm), "{to}: {reloaded:?}");
    };
    let pairs = [
        // An object more.
        ("n.value += 1;", "rows.push({ id: n.value, name: \"more\" }); n.value += 1;"),
        // A closure more, which stands before others.
        ("const press", "const first = () => { n.value = rows.length; }; first(); const press"),
        // One less.
        ("const first = () => { n.value = rows.length; }; first(); ", ""),
        // A module of std's the program had not loaded.
        ("return `${n.value}", "const m = new Map<string, number>(); m.set(\"a\", 1); return `${m.size} ${n.value}"),
        // A type more.
        ("const rows: Row[]", "const both: [number, boolean] = [start, true]; if (both[1]) n.value = both[0]; const rows: Row[]"),
        // A call that throws, caught.
        ("press(); const m", "try { if (n.value > 90) throw new Error(\"many\"); press(); } catch (e) { n.value = 0; } const m"),
    ];
    for (i, (from, to)) in pairs.into_iter().enumerate() {
        save(&mut d, from, to);
        assert!(asked(&d).is_some(), "{to}: it says something new");
        // (Without it the next one asks the whole program too, whatever it says.)
        let (was, is) = match i % 2 {
            0 => ("n.value += 1;", "n.value = n.value + 1 * 3;"),
            _ => ("n.value = n.value + 1 * 3;", "n.value += 1;"),
        };
        let renewed = d.renew(&Default::default());
        assert_eq!(renewed, Some(Ok(())), "{to}");
        save(&mut d, was, is);
        assert_eq!(asked(&d), None, "after {to}");
        // Values alone are put into the program that runs, whose numbers are its own.
        let before = d.literals;
        save(&mut d, "i < 3", "i < 4");
        save(&mut d, "i < 4", "i < 3");
        assert_eq!(d.literals, before + 2, "after {to}");
    }
}

/// Sources that changed since, in whatever file: the check is of another program than the one that runs.
#[test]
fn a_check_of_another_program_is_not_taken() {
    let edited = PAGE.replace(
        "n.value += 1;",
        "rows.push({ id: n.value, name: \"more\" }); n.value += 1;",
    );
    for (file, text) in [
        (
            "main.velt",
            edited.replace("n.value += 1;", "n.value += 2;"),
        ),
        ("main.velt", edited.replace("STEP = 2", "STEP = 3")),
        ("more.velt", MORE.replace("n * 2", "n * 3")),
    ] {
        let mut d = start();
        d.reload(&[("main.velt", &edited)]);
        write(d.dir.path(), &[(file, &text)]);
        let renewed = d.renew(&Default::default()).expect("nobody waits");
        let why = renewed.expect_err("another program");
        println!("{why}");
        // The save that wrote it goes on from the check there was.
        let reloaded = d.reload(&[(file, &text)]);
        assert!(!matches!(reloaded, Reload::Refused(why) if why.contains("internal")));
    }
}

/// A save that comes ends it, and nothing of it is taken.
#[test]
fn one_that_waits_ends_it() {
    let mut d = start();
    let edited = PAGE.replace(
        "n.value += 1;",
        "rows.push({ id: n.value, name: \"more\" }); n.value += 1;",
    );
    d.reload(&[("main.velt", &edited)]);
    let waiting = velt_sema::Waiting::default();
    waiting.store(true, Ordering::Relaxed);
    assert_eq!(d.renew(&waiting), None);
    let again = edited.replace("n.value += 1;", "n.value = n.value + 1 * 3;");
    assert!(matches!(d.reload(&[("main.velt", &again)]), Reload::Warm));
    assert!(asked(&d).is_some(), "the kept check is the first one still");
}
