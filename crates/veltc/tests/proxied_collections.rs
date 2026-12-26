//! A `Map` or a `Set`, or a weak one, behind a typed proxy: what each keeps inside is no property a trap
//! answers for (velt_vir lower/proxy_typed/private.rs). Its methods end with Node's message, and std's code for maps
//! asks no trap in a program whose proxies may stand for one.

mod no_window;
mod test_dir;

/// One operation of a proxied collection, by its name in the arguments.
const OPS: &str = r#"const op = process.argv[2] ?? "";
const m: Map<string, number> = new Proxy(new Map<string, number>([["a", 1]]), {});
const s: Set<string> = new Proxy(new Set<string>(["x"]), {});
const key = { id: 1 };
const w: WeakMap<object, number> = new Proxy(new WeakMap<object, number>(), {});
const ws: WeakSet<object> = new Proxy(new WeakSet<object>(), {});
function run(op: string): void {
  switch (op) {
    case "map get": console.log(m.get("a")); break;
    case "map set": m.set("b", 2); break;
    case "map has": console.log(m.has("a")); break;
    case "map delete": console.log(m.delete("a")); break;
    case "map clear": m.clear(); break;
    case "map size": console.log(m.size); break;
    case "map forEach": m.forEach((v, k) => console.log(k, v)); break;
    case "map keys": console.log([...m.keys()]); break;
    case "map values": console.log([...m.values()]); break;
    case "map entries": console.log([...m.entries()]); break;
    case "map for": for (const [k, v] of m) console.log(k, v); break;
    case "map spread": console.log([...m]); break;
    case "map copy": console.log(new Map(m).size); break;
    case "set add": s.add("y"); break;
    case "set has": console.log(s.has("x")); break;
    case "set delete": console.log(s.delete("x")); break;
    case "set clear": s.clear(); break;
    case "set size": console.log(s.size); break;
    case "set forEach": s.forEach((v) => console.log(v)); break;
    case "set keys": console.log([...s.keys()]); break;
    case "set values": console.log([...s.values()]); break;
    case "set entries": console.log([...s.entries()]); break;
    case "set for": for (const v of s) console.log(v); break;
    case "set spread": console.log([...s]); break;
    case "set copy": console.log(new Set(s).size); break;
    case "weakmap get": console.log(w.get(key)); break;
    case "weakmap set": w.set(key, 1); break;
    case "weakmap has": console.log(w.has(key)); break;
    case "weakmap delete": console.log(w.delete(key)); break;
    case "weakset add": ws.add(key); break;
    case "weakset has": console.log(ws.has(key)); break;
    case "weakset delete": console.log(ws.delete(key)); break;
  }
}
run(op);
"#;

/// The messages of Node 22 for them, each of a `TypeError`.
const NODE: [(&str, &str); 32] = [
    (
        "map get",
        "Method Map.prototype.get called on incompatible receiver #<Map>",
    ),
    (
        "map set",
        "Method Map.prototype.set called on incompatible receiver #<Map>",
    ),
    (
        "map has",
        "Method Map.prototype.has called on incompatible receiver #<Map>",
    ),
    (
        "map delete",
        "Method Map.prototype.delete called on incompatible receiver #<Map>",
    ),
    (
        "map clear",
        "Method Map.prototype.clear called on incompatible receiver #<Map>",
    ),
    (
        "map size",
        "Method get Map.prototype.size called on incompatible receiver #<Map>",
    ),
    (
        "map forEach",
        "Method Map.prototype.forEach called on incompatible receiver #<Map>",
    ),
    (
        "map keys",
        "Method Map.prototype.keys called on incompatible receiver #<Map>",
    ),
    (
        "map values",
        "Method Map.prototype.values called on incompatible receiver #<Map>",
    ),
    (
        "map entries",
        "Method Map.prototype.entries called on incompatible receiver #<Map>",
    ),
    (
        "map for",
        "Method Map.prototype.entries called on incompatible receiver #<Map>",
    ),
    (
        "map spread",
        "Method Map.prototype.entries called on incompatible receiver #<Map>",
    ),
    (
        "map copy",
        "Method Map.prototype.entries called on incompatible receiver #<Map>",
    ),
    (
        "set add",
        "Method Set.prototype.add called on incompatible receiver #<Set>",
    ),
    (
        "set has",
        "Method Set.prototype.has called on incompatible receiver #<Set>",
    ),
    (
        "set delete",
        "Method Set.prototype.delete called on incompatible receiver #<Set>",
    ),
    (
        "set clear",
        "Method Set.prototype.clear called on incompatible receiver #<Set>",
    ),
    (
        "set size",
        "Method get Set.prototype.size called on incompatible receiver #<Set>",
    ),
    (
        "set forEach",
        "Method Set.prototype.forEach called on incompatible receiver #<Set>",
    ),
    (
        "set keys",
        "Method Set.prototype.values called on incompatible receiver #<Set>",
    ),
    (
        "set values",
        "Method Set.prototype.values called on incompatible receiver #<Set>",
    ),
    (
        "set entries",
        "Method Set.prototype.entries called on incompatible receiver #<Set>",
    ),
    (
        "set for",
        "Method Set.prototype.values called on incompatible receiver #<Set>",
    ),
    (
        "set spread",
        "Method Set.prototype.values called on incompatible receiver #<Set>",
    ),
    (
        "set copy",
        "Method Set.prototype.values called on incompatible receiver #<Set>",
    ),
    (
        "weakmap get",
        "Method WeakMap.prototype.get called on incompatible receiver #<WeakMap>",
    ),
    (
        "weakmap set",
        "Method WeakMap.prototype.set called on incompatible receiver #<WeakMap>",
    ),
    (
        "weakmap has",
        "Method WeakMap.prototype.has called on incompatible receiver #<WeakMap>",
    ),
    (
        "weakmap delete",
        "Method WeakMap.prototype.delete called on incompatible receiver #<WeakMap>",
    ),
    (
        "weakset add",
        "Method WeakSet.prototype.add called on incompatible receiver #<WeakSet>",
    ),
    (
        "weakset has",
        "Method WeakSet.prototype.has called on incompatible receiver #<WeakSet>",
    ),
    (
        "weakset delete",
        "Method WeakSet.prototype.delete called on incompatible receiver #<WeakSet>",
    ),
];

const MAPS: &str = "const byId = new Map<number, string>([[1, \"a\"]]);
const names = new Set<string>([\"x\"]);
function asMap(x: any): Map<number, string> | null {
  return x instanceof Map ? (x as Map<number, string>) : null;
}
function asSet(x: any): Set<string> | null {
  return x instanceof Set ? (x as Set<string>) : null;
}
class Box { n = 1; }
function asBox(x: any): Box | null {
  return x instanceof Box ? (x as Box) : null;
}
const state: any = new Proxy(new Box(), {
  get(t: any, k: any): any {
    if (k === \"bad\") throw new Error(\"no\");
    return Reflect.get(t, k);
  },
});
byId.set(2, \"b\");
byId.delete(1);
names.delete(\"x\");
console.log(asBox(state)?.n, asMap(byId)?.size, asSet(names)?.size);
";

/// The program `src` in a directory of its own, for `velt` with `args`.
fn velt(src: &str, args: &[&str]) -> (test_dir::TestDir, std::process::Output) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{err}");
    (dir, out)
}

#[test]
fn a_method_of_a_proxied_collection_ends_as_in_node() {
    let exe = format!("ops{}", std::env::consts::EXE_SUFFIX);
    let (dir, _) = velt(OPS, &["build", "main.velt", "-o", &exe]);
    let mut wrong = vec![];
    for (op, says) in NODE {
        let out = crate::no_window::command(dir.path().join(&exe))
            .arg(op)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        if out.status.success() || !err.contains(&format!("TypeError: {says}")) {
            wrong.push(format!("{op}: {err}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The functions of `vir` that ask a proxy's trap, by name.
fn askers(vir: &str) -> Vec<&str> {
    let mut name = "";
    let mut out = vec![];
    for l in vir.lines() {
        if l.starts_with("fn#") {
            name = l;
        } else if l.contains(" _Gproxyget") || l.contains(" _Gproxyset") {
            out.push(name);
        }
    }
    out
}

#[test]
fn no_trap_is_asked_for_the_fields_of_a_map() {
    let (_dir, out) = velt(MAPS, &["build", "main.velt", "--emit", "vir"]);
    let vir = String::from_utf8_lossy(&out.stdout);
    let maps = |f: &&str| {
        ["P3langP3mapP", "N3MapM", "N3SetM", "N7WeakMapM"]
            .iter()
            .any(|m| f.contains(m))
    };
    let own: Vec<&str> = askers(&vir).into_iter().filter(maps).collect();
    assert!(own.is_empty(), "{own:#?}");
    assert!(
        !askers(&vir).is_empty(),
        "no class of the program is behind a proxy"
    );
}
