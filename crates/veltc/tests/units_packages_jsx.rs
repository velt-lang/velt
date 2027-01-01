//! JSX that a package writes to an output (velt_sema `collect/jsx_written.rs`), with the package checked
//! in std's unit (`units_packages.rs`): its lists, its function values and the tags the program uses of it.

mod no_window;
mod test_dir;
mod units_packages_ways;

use units_packages_ways::*;

const LIB: &str = r#"import { type Child, elements, Out } from "./core";
export { elements, Out };
export function made<P>(draw: (props: P, out: Out) => void): (props: P, out: Out) => void { return draw; }
export function Card(props: { title: string }) { return <div title={props.title}><Line n={2} /></div>; }
function Line(props: { n: number }) { return <i>{props.n}</i>; }
export const List = made((p: { names: string[] }) => <ul>{p.names.map((n) => <Line n={n.length} />)}</ul>);
"#;

const APP: &str = r#"import { Card, elements, List, Out } from "lib";
function Page(props: { names: string[] }) { return <p><Card title="t" /><List names={props.names} /></p>; }
const out = new Out();
const draw: (out: Out) => void = () => <Page names={["aa", "b"]} />;
draw(out);
console.log(out.parts.join(""), elements.made);
"#;

#[test]
fn jsx_a_package_writes_is_written_from_a_unit() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", APP);
    let golden =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang/_jsx_write");
    let put = |path: &str, text: &str| std::fs::write(dir.join(path), text).unwrap();
    let of = |path: &str| std::fs::read_to_string(golden.join(path)).unwrap();
    put("lib/src/lib.velt", LIB);
    put("lib/src/core.velt", &of("core.velt"));
    let runtime = of("out/jsx-runtime.velt").replace("\"../core\"", "\"./core\"");
    put("lib/src/jsx-runtime.velt", &runtime);
    for (path, source) in [("lib/package.velt", "./src"), ("app/package.velt", "lib")] {
        let manifest = std::fs::read_to_string(dir.join(path)).unwrap();
        let with = format!("version: \"0.1.0\", jsx: {{ importSource: \"{source}\" }},");
        put(path, &manifest.replace("version: \"0.1.0\",", &with));
    }
    let drawn = "<p><div title=\"t\"><i>2</i></div><ul><i>2</i><i>1</i></ul></p> 0\n";
    let made = same(dir, ALL);
    assert!(made.ok, "{}", made.said);
    assert_eq!(made.out, drawn);
    let loaded = run(dir, ALL);
    assert!(loaded.ok && loaded.loaded > 0, "{}", loaded.said);
    assert_eq!(loaded.out, drawn);
}
