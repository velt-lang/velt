//! The props of an element with an automatic runtime take the keys of a spread object that its type
//! lacks. When the props go to another task, a closure under such a key that changes a variable goes
//! with them, wherever the object was made or kept (`ownership/local_async/containers`): only an
//! object followed to a plain literal is known to have none.

mod common;

use common::programs::{load_src_at, repo_root};

const PROGRAM: &str = r#"// @jsxImportSource ./_jsx_record
import { channel } from "velt/sync";
class Msg { props: Record<string, any> = {}; }
type At = { label: string };
type Outer = { label: string; at: At };
class Holder { at: At; constructor(at: At) { this.at = at; } }
function id(x: At): At { return x; }
async function main(): Promise<void> {
  let n = 0;
  const kept: any = () => { n += 1; };
  const c = channel<Msg>(4);
  SOURCE
  const v = <box {...SPREAD} />;
  const msg = new Msg();
  msg.props = v.props;
  await c.send(msg);
  kept();
  console.log(n);
}
await main();
"#;

/// An object with a closure its type doesn't show.
const HIDDEN: &str = r#"({ label: "l", go: () => { n += 1; } } as any as At)"#;

fn refused(source: &str, spread: &str) -> Option<String> {
    let src =
        (PROGRAM.replace("SOURCE", source).replace("SPREAD", spread)).replace("HIDDEN", HIDDEN);
    let l = load_src_at(&repo_root().join("tests/golden/lang/main.velt"), &src);
    let (p, d) = l.check();
    p.is_none().then(|| l.render(&d))
}

#[test]
fn props_of_plain_objects_hold_nothing_else() {
    for (source, spread) in [
        (r#"const at: At = { label: "l" };"#, "at"),
        (
            r#"const make = (): At => ({ label: "l" }); const at: At = { label: "l" }; make();"#,
            "at",
        ),
        (
            r#"const a: At = { label: "a" }; const b: At = { label: "b" };"#,
            "(n === 0 ? a : b)",
        ),
    ] {
        assert_eq!(refused(source, spread), None, "{source} {spread}");
    }
}

#[test]
fn a_closure_behind_a_spread_objects_type_crosses_with_the_props() {
    for (source, spread) in [
        ("const at = HIDDEN;", "at"),
        ("const at = id(HIDDEN);", "at"),
        ("const make = (): At => HIDDEN;", "make()"),
        ("const h = new Holder(HIDDEN);", "h.at"),
        (r#"const o: Outer = { label: "x", at: HIDDEN };"#, "o.at"),
        ("const xs: At[] = [HIDDEN];", "xs[0]"),
        ("const [a] = [HIDDEN];", "a"),
        (
            r#"const m = new Map<string, At>([["a", HIDDEN]]);"#,
            r#"m.get("a")!"#,
        ),
        (
            r#"const a = HIDDEN; const b: At = { ...a, label: "z" };"#,
            "b",
        ),
        (
            r#"const a = HIDDEN; const p: At = { label: "p" };"#,
            "(n === 0 ? a : p)",
        ),
        (
            r#"let at: At = { label: "l" }; const set = () => { at = HIDDEN; }; set();"#,
            "at",
        ),
        (
            r#"const at: At = { label: "l" }; (at as any).go = () => { n += 1; };"#,
            "at",
        ),
        (
            r#"const o = { label: "x", at: { label: "l", go: () => { n += 1; } } } as any as Outer;"#,
            "o.at",
        ),
    ] {
        let errors = refused(source, spread).unwrap_or_default();
        let told = errors.contains("captured `n`") || errors.contains("changes `n`");
        assert!(told, "{source} {spread}: {errors}");
    }
}
