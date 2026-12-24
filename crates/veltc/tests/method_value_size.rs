//! What a class an `any` may hold costs in a program with a `Proxy` (velt_vir's lower/proxy_method.rs):
//! each of its methods can be read as a value there, which is a mark that tells which method it is. The
//! mark has no use for the types of the method's parameters and result, so none of them gets the code of a
//! value held as `any` for it.

mod no_window;
mod test_dir;

/// The types that have the code of a member read through `any` in the release VIR of `src`.
fn types_read_through_any(src: &str) -> Vec<String> {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir", "--release"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let vir = String::from_utf8_lossy(&out.stdout);
    let name = |l: &str| Some(l.split_once("_Ganyget_")?.1.split('(').next()?.to_string());
    (vir.lines().filter(|l| l.starts_with("fn#")))
        .filter_map(name)
        .collect()
}

#[test]
fn a_method_read_as_a_value_brings_none_of_its_types() {
    // `m<i>` takes and gives types of its own; the odd ones may throw.
    let program = |n: usize| {
        let each = |f: &dyn Fn(usize) -> String| (0..n).map(f).collect::<String>();
        let types = each(&|i| {
            format!("interface A{i} {{ a{i}: number }}\ninterface B{i} {{ b{i}: string[] }}\n")
        });
        let methods = each(&|i| {
            let throws = if i % 2 == 1 {
                "if (n > 9) { throw new Error(\"m\"); } "
            } else {
                ""
            };
            format!("  m{i}(x: A{i}, n: number): B{i} {{ {throws}return {{ b{i}: [String(x.a{i} + n)] }}; }}\n")
        });
        let calls = each(&|i| format!("console.log(k.m{i}({{ a{i}: 1 }}, 2).b{i}[0]);\n"));
        format!(
            "{types}class K {{\n  id = 1;\n{methods}}}\nconst k = new K();\n{calls}
function fwd(t: any): any {{
  return new Proxy(t, {{ get(o, x, r) {{ return Reflect.get(o, x, r); }} }});
}}
const p = fwd(k) as K;
console.log(p.id, p.m0({{ a0: 1 }}, 2).b0[0]);\n"
        )
    };
    let (few, many) = (
        types_read_through_any(&program(2)),
        types_read_through_any(&program(8)),
    );
    assert_eq!(few.len(), many.len(), "{many:#?}");
}
