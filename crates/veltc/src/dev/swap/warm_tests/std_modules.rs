//! Edits after which the program needs a module of std that its first check didn't load.

use super::*;

/// Code that calls a function of std by a module the first check had no need of is checked cold,
/// which loads it: the first text given to `console.log` as a format (it was printed with its `%d`),
/// a comparison of a `bigint` with a number.
#[test]
fn an_edit_that_first_needs_a_module_of_std_is_checked_cold() {
    for (body, from, to) in [
        (
            "const t: [number, string] = [7, \"a %d b\"]; console.log(t[0], 5);",
            "t[0]",
            "t[1]",
        ),
        (
            "const s = \"a %d b\" + 1; console.log(s.length, 5);",
            "s.length",
            "s",
        ),
        (
            "const b = BigInt(5); const n = 4; console.log(b > BigInt(4), n);",
            "BigInt(4),",
            "n,",
        ),
    ] {
        let src = format!("function main() {{ {body} }}\n");
        refused(&edit(&src, from, to), "std code");
    }
}

/// A generator that an object held as `any` gives is converted by a function of a std module that
/// only a pass after the bodies asks for. A reload has no way to load it, and says so: what it made
/// without it is another program, whatever the versions' facts say.
#[test]
fn a_std_module_that_a_pass_after_the_bodies_needs_refuses_the_reload() {
    let src = "type Plugin = { name: string; stream?: (n: number) => AsyncGenerator<string> };
const held: any = {
  name: \"p\",
  stream: async function* (n: number) { for (let i = 0; i < n; i++) yield `v${i}`; },
};
function apart(n: number): number { return n * 2; }
async function run(p: Plugin): Promise<string> {
  let out = p.name;
  if (p.stream) for await (const s of p.stream(3)) out += s;
  return out;
}
async function main() { console.log(apart(2), await run(held as Plugin)); }
";
    let out = edit(src, "return n * 2;", "const k = n * 5; return k;");
    refused(&out, "a pass after the bodies needs a std module");
}
