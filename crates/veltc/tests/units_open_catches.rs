//! A `catch` in std or in a package around a call that a program makes throw (velt_sema
//! `throws::open_catches`): the unit gave it the one error type, so no program is checked once more for it.
//! A function that is, is named by `VELT_UNITS_SAY` with the call, which is what these tests look for: it
//! covers a new one of std too.

mod no_window;
mod test_dir;
mod units_packages_ways;

use units_packages_ways::*;

/// The line of a function that costs the program a round.
const NAMED: &str = "one more round:";

fn none_named(ran: &Ran, what: &str) {
    assert!(ran.ok, "{what}: {}", ran.said);
    let named: Vec<&str> = ran.said.lines().filter(|l| l.contains(NAMED)).collect();
    assert!(named.is_empty(), "{what}: {named:#?}");
}

/// Proxies, overrides, a `toString`, an iterator and a stream of the program's, each of which throws.
const THROWS: &str = r#"import { named } from "lib";

const p: any = new Proxy({ a: 1 } as any, {
  get(t: any, k: any): any {
    if (k !== "a") throw new RangeError("no b");
    return t[k];
  },
  set(t: any, k: any, v: any): boolean {
    throw new TypeError("no set");
  },
  deleteProperty(t: any, k: any): boolean {
    throw new TypeError("no delete");
  },
  ownKeys(t: any): string[] {
    throw new TypeError("no keys");
  },
});
class Loud {
  toString(): string {
    throw new RangeError("loud");
  }
}
class Rows implements Iterable<number> {
  [Symbol.iterator](): Iterator<number> {
    throw new RangeError("rows");
  }
}
class Bad extends Map<string, number> {
  get(k: string): number | undefined {
    throw new RangeError("get");
  }
}
function tried(name: string, f: () => void): void {
  try {
    f();
    console.log(name, "went on");
  } catch (e) {
    console.log(name, String(e));
  }
}
tried("read", () => console.log(p.b));
tried("write", () => {
  p.a = 2;
});
tried("delete", () => {
  delete p.a;
});
tried("keys", () => console.log(Object.keys(p).length));
tried("text", () => console.log(`${new Loud()}`));
tried("rows", () => console.log([...new Rows()].length));
tried("map", () => console.log(new Bad().get("a")));
tried("thrown", () => {
  throw p;
});
console.log(named());
"#;

#[test]
fn no_function_of_std_is_checked_again_for_what_a_program_throws() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", THROWS);
    let std = How::Units {
        packages: "0",
        make: true,
    };
    for by in ["made", "from disk"] {
        none_named(&same(dir, std), by);
    }
}

/// The package catches what a `toString` of the program's throws, by calls through `any`, which have the one
/// error type in every unit. A program that overrides a method of a package's class or implements an interface
/// of one has the package checked with it, not in the unit: so a package has no such function today, and this
/// tells of the first.
#[test]
fn no_function_of_a_package_is_either() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let app = r#"import { listOf, textOf } from "lib";

class Loud {
  toString(): string {
    throw new RangeError("loud");
  }
}
console.log(textOf(1), textOf(new Loud()));
console.log(listOf([1, 2]), listOf([new Loud()]));
"#;
    write(dir, "a", "n", app);
    std::fs::write(
        dir.join("lib/src/lib.velt"),
        r#"function text(v: any): string {
  return `<${v}>`;
}
export function textOf(v: any): string {
  try {
    return `${v}`;
  } catch (e) {
    return "caught " + String(e);
  }
}
/** Through a function of its own. */
export function listOf(all: any[]): string {
  try {
    return all.map((v) => text(v)).join() + text(all.length);
  } catch (e) {
    return "caught " + String(e);
  }
}
"#,
    )
    .unwrap();
    for (by, how) in [("made", ALL), ("from disk", ALL), ("over std's", How::Over)] {
        let ran = same(dir, how);
        none_named(&ran, by);
        assert!(left_out(&ran).is_empty(), "{by}: {}", ran.said);
        assert_eq!(
            ran.out,
            "1 caught RangeError: loud\n<1>,<2><2> caught RangeError: loud\n"
        );
    }
}

/// Functions of std with such a `catch`, each run with an error in it.
const CAUGHT: &str = r#"class Loud { toString(): string { throw new RangeError("loud " + "text"); } }
class Mine extends Error { constructor(m: string) { super(m + "!"); } }
const p: any = new Proxy({ a: 1 } as any, {
  get(t: any, k: any): any { if (k !== "a") throw new RangeError("no " + String(k)); return t[k]; },
});
let sum = 0;
let last = "";
function tried(f: () => void): void {
  try { f(); } catch (e) { const s = String(e); sum += s.length; last = s; }
}
const kept: string[] = [];
for (let i = 0; i < 40; i++) {
  tried(() => { new RegExp("(" + i); });
  tried(() => { new RegExp("[z-a]" + i, "gg"); });
  try { new RegExp("(" + i); } catch (e) { kept.push((e as Error).message); }
  tried(() => { console.log(`${new Loud()}`); });
  tried(() => { throw new Mine("m" + i); });
  tried(() => { JSON.parse("{\"a\": " + i); });
  tried(() => { console.log(p.b); });
  tried(() => { [3, 1, 2].sort((a, b) => { throw new Mine("sort" + i); }); });
  tried(() => { new Uint8Array(new ArrayBuffer(8), 3 + (i % 2), 100); });
  tried(() => { decodeURIComponent("%" + i); });
  const u = new Uint8Array(4 + (i % 3)).slice(1);
  sum += u.length;
}
console.log(sum, last, kept.length, kept[7], kept[39]);
"#;

/// What a `catch` of the unit takes, a whole build may have as a union, and share more of what it reads of it
/// (`units_keeps`): from the unit too each value lives as long as it is used, and is freed once.
#[test]
fn what_a_catch_of_the_unit_takes_is_freed_once() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    std::fs::write(dir.join("main.velt"), CAUGHT).unwrap();
    let run = |units: &str| {
        let program = dir.join(format!("out{units}{}", std::env::consts::EXE_SUFFIX));
        let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "main.velt", "-o"])
            .arg(&program)
            .current_dir(dir)
            .env("VELT_UNITS", units)
            .env("VELT_UNITS_DISK", dir.join("units"))
            .env("VELT_UNITS_MAKE", "1")
            .env("VELT_BUILD_CACHE", "off")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "{units}: {said}");
        let ran = no_window::command(&program)
            .env("VELT_DEBUG_ALLOC", "1")
            .env("VELT_RC_STATS", "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ran.stderr).into_owned();
        assert!(ran.status.success(), "{units}: {said}");
        let blocks = said
            .split("blocks=")
            .nth(1)
            .and_then(|b| b.split_whitespace().next());
        let blocks = blocks.unwrap_or_else(|| panic!("{units}: no count in {said}"));
        let (made, freed) = blocks.split_once('/').unwrap();
        assert!(made == freed && made != "0", "{units}: {blocks}");
        String::from_utf8_lossy(&ran.stdout).into_owned()
    };
    assert_eq!(run("off"), run("2"));
}
