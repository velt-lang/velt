//! Layers of a program, each with an async function in a field that calls the layer below and
//! rejects with an error of its own (#7066). What a layer rejects with was known a round after the
//! one below it, so 40 layers were refused when the rounds ran out. Every function may throw, so
//! nothing is found by rounds.
//! The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one program:
//! this file has one test.

mod common;

use std::fmt::Write;

use common::programs::ok_src;

const LAYERS: usize = 40;

fn program() -> String {
    let mut src = String::from(
        r#"function main(): void {}
class E0 extends Error {}
type Load = (key: string) => Promise<string>;
class L0 {
  load: Load = async (key) => {
    if (key === "") {
      throw new E0("empty");
    }
    return key;
  };
}
"#,
    );
    for i in 1..LAYERS {
        let below = i - 1;
        write!(
            src,
            r#"class E{i} extends Error {{}}
type Load{i} = (key: string) => Promise<string>;
class L{i} {{
  load: Load{i} = async (key) => key;
  below = new L{below}();
  constructor() {{
    this.load = async (key) => {{
      try {{
        return await this.below.load(key);
      }} catch (e) {{
        if (e instanceof E{below}) {{
          throw new E{i}(`{i}: ${{e.message}}`);
        }}
        throw e;
      }}
    }};
  }}
}}
"#
        )
        .expect("a String takes any text");
    }
    src
}

#[test]
fn layers_take_no_round_each() {
    let before = velt_sema::check_rounds();
    ok_src(&program());
    assert_eq!(velt_sema::check_rounds() - before, 1);
}
