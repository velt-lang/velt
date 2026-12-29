//! A std body whose check for the program was rolled back is checked again, and its closures are
//! made again in the same definitions (velt_sema `Ctx::redefine_closure`). They are of the
//! program's unit, as the body is: left out of it, the move check doesn't see that two of them take
//! over one variable, and both let go of it.
//!
//! The planted fault is in compilers with debug assertions only.
#![cfg(debug_assertions)]

mod no_window;
mod std_copy;
mod test_dir;

/// The module added to the copy of std. `Object.hasOwn` of an `any` asks something of the program,
/// so both functions are checked again for one with a `Proxy`: `described` only on the way to
/// `property`, once the try of a signature that asked for it is undone.
const PROBE: &str = r#"// velt/probe: two closures of std that take over one variable
import { share } from "velt/lang/intrinsics";

/** A getter and a setter of `f`'s member `k`. */
export function described(f: any, k: string): any {
  if (Object.hasOwn(f, "never")) {
    return undefined;
  }
  const held = share(f);
  const read = (): any => held[k];
  const write = (v: any): void => {
    held[k] = v;
  };
  return { get: read, set: write };
}

/** [`described`], for the program. */
export function property(f: any, k: string): any {
  if (Object.hasOwn(f, "never")) {
    return undefined;
  }
  return described(f, k);
}
"#;

/// The first signature of `taken` is tried with the arrow function, whose `try` asks what `First.of`
/// throws, and so what `described` does; it doesn't fit, and its check is undone with theirs. The
/// second asks nothing of them.
const PROGRAM: &str = r#"import { property } from "velt/probe";

class Box {
  text = "a text long enough to be counted";
  size = 3;
}

const box: any = new Box();
const seen: any = new Proxy(box, {});

class First {
  readonly size: string = "3";
  of(): any {
    return property(box, "size");
  }
}
class Second {
  readonly size: number = 4;
  of(): any {
    return undefined;
  }
}
function taken(f: (from: First) => number): number;
function taken(f: (from: Second) => number): number;
function taken(f: any): number {
  return f(new Second());
}
const twice = taken((from) => {
  try {
    from.of();
  } catch (e) {
    console.log("not thrown");
  }
  const n: number = from.size * 2;
  return n;
});
for (let i = 0; i < 5; i++) {
  const d: any = new First().of();
  d.set(d.get() + 1);
}
console.log(box.size, box.text, typeof seen, twice);
"#;

const PRINTS: &str = "8 a text long enough to be counted object 8\n";

/// `velt run` of [`PROGRAM`] by units with the checking allocator: whether it passed, what it
/// printed, and its stderr. `planted`: the closures made again are not listed.
fn run(planted: bool) -> (bool, String, String) {
    let dir = test_dir::TestDir::new();
    let std = std_copy::with_probe(dir.path(), PROBE);
    let app = dir.path().join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("main.velt"), PROGRAM).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["run", "main.velt"])
        .current_dir(&app)
        .env("VELT_STD", &std)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_SAY", "1")
        .env("VELT_DEBUG_ALLOC", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_DISK")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_UNITS_MAKE")
        .env_remove("VELT_UNITS_UNLISTED");
    if planted {
        cmd.env("VELT_UNITS_UNLISTED", "1");
    }
    let out = cmd.output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.success(), text(&out.stdout), text(&out.stderr))
}

const REFUSED: &str = "is made by the program's unit, which doesn't list it";

#[test]
fn two_closures_of_a_std_body_checked_again_share_the_variable_they_take_over() {
    let (passed, printed, said) = run(false);
    assert!(passed, "{said}");
    assert_eq!(printed, PRINTS, "{said}");
    assert!(!said.contains(REFUSED), "{said}");
}

/// A closure its unit doesn't list: the program is checked again whole, and is right.
#[test]
fn a_program_with_a_closure_its_unit_does_not_list_is_checked_whole() {
    let (passed, printed, said) = run(true);
    assert!(passed, "{said}");
    assert!(said.contains(REFUSED), "{said}");
    assert_eq!(printed, PRINTS, "{said}");
}
