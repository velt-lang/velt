//! A program whose calls through `any` throw (`throws::any_calls`, #1938) is checked in one round
//! when it converts the throwing function to `any` before a type counts those calls (#3980):
//! the check finds the flag while bodies are checked, and its inference runs again with it.
//! Where a type counted them as nothing first (a `catch` checked before the conversion), the
//! program is checked again with the flag, as before.
//! Each program is checked on its own, so the process-wide round counter
//! (`velt_sema::check_rounds`) counts its rounds: this file has one test.

mod common;

use common::programs::ok_src;

const THROWER: &str = "class Neg extends Error {}\nfunction check(x: number): number {\n  if (x < 0) {\n    throw new Neg(\"neg\");\n  }\n  return x;\n}\n";

/// How many rounds checking `src` (after [`THROWER`]) takes; it must check.
fn rounds(src: &str) -> usize {
    let before = velt_sema::check_rounds();
    ok_src(&format!("{THROWER}{src}"));
    velt_sema::check_rounds() - before
}

#[test]
fn flagged_in_one_round_when_converted_first() {
    // No call through `any`: one round.
    assert_eq!(rounds("console.log(check(1));\n"), 1);
    // Converted, then called and caught in the same body.
    let caught = "function main(): void {\n  const f: any = check;\n  try {\n    f(-1);\n  } catch (e) {\n    console.log(\"caught\");\n  }\n}\nmain();\n";
    assert_eq!(rounds(caught), 1);
    // Converted into a field of an object held as `any`.
    let field = "function main(): void {\n  const o: any = { run: (x: number) => check(x) };\n  try {\n    o.run(-1);\n  } catch (e) {\n    console.log(\"caught\");\n  }\n}\nmain();\n";
    assert_eq!(rounds(field), 1);
    // Called through `any` with no `catch`: no type counts the calls while bodies are checked.
    let uncaught = "function main(): void {\n  const f: any = check;\n  f(1);\n}\nmain();\n";
    assert_eq!(rounds(uncaught), 1);
    // The `catch` is checked before the function that converts: checked again with the flag.
    let late = "function call(f: any): void {\n  try {\n    f(-1);\n  } catch (e) {\n    console.log(\"caught\");\n  }\n}\nfunction main(): void {\n  call(check);\n}\nmain();\n";
    assert_eq!(rounds(late), 2);
    // Calls through `any`, but no throwing function converted: one round, as before.
    let plain = "function main(): void {\n  const f: any = (x: number) => x + 1;\n  try {\n    f(1);\n  } catch (e) {\n    console.log(\"caught\");\n  }\n}\nmain();\n";
    assert_eq!(rounds(plain), 1);
}
