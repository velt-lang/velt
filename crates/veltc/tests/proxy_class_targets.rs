//! Which classes a proxy may stand for (#7708, velt_vir `lower/proxy_close/origin.rs`): each read of
//! a public field of one of them asks whether it holds a proxy, and each array type among those
//! fields may be a view in the whole program. A class that no `new Proxy` of the program can stand
//! for pays for none of it.

mod no_window;
mod test_dir;

/// A class cast out of an `any`, in a program with a proxy.
const TABLE: &str = "class Table { p: f32[] = [0.5]; }
const held: any[] = [new Table()];
const back = held[0] as Table;
console.log(back.p.length);
";

fn velt(args: &[&str], src: &str) -> std::process::Output {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .env("VELT_DEBUG_PROXY", "1")
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{src}\n{err}");
    out
}

/// The classes a proxy may stand for in `src`, as `VELT_DEBUG_PROXY` lists them.
fn classes(src: &str) -> Vec<String> {
    let out = velt(&["run", "main.velt"], src);
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    let line = (err.lines())
        .find_map(|l| l.strip_prefix("velt: proxiable types: "))
        .unwrap_or_else(|| panic!("no list of types\n{err}"));
    (line.split("class ").skip(1))
        .map(|c| c.split(' ').next().unwrap().to_string())
        .collect()
}

#[test]
fn a_class_no_proxy_stands_for_pays_for_none() {
    let literal =
        format!("{TABLE}const p: any = new Proxy({{}} as any, {{}});\nconsole.log(typeof p);\n");
    assert!(classes(&literal).is_empty());
    let out = velt(&["build", "main.velt", "--emit", "llvm"], &literal);
    let ir = String::from_utf8_lossy(&out.stdout);
    assert!(ir.contains("define"), "no IR");
    assert!(!ir.contains("arrayViewSync"), "an `f32[]` may be a view");

    // Through a `const` of type `any`: what was put into it.
    let props = "class Props { t = 1; }
function wrap(p: Props): Props { const all: any = p; return new Proxy(all, {}) as Props; }
console.log(wrap(new Props()).t);
";
    assert_eq!(classes(&format!("{TABLE}{props}")), ["Props"]);
}

/// Values no proxy can be: they don't make every class count.
#[test]
fn what_no_proxy_can_be_counts_nothing() {
    let literal = "const p: any = new Proxy({} as any, {});\nconsole.log(typeof p);\n";
    // A type asked at run time by a nothing: each branch of `Asked` is one.
    let asked =
        "type Asked<T> = [T] extends [string] ? null : [T] extends [number] ? undefined : void;
function plain<T>(): boolean { const p: any = undefined as Asked<T>; return p === undefined; }
console.log(plain<number>());
";
    assert!(classes(&format!("{TABLE}{literal}{asked}")).is_empty());
    // The default of a destructured `any`.
    let default = "class M { a: any = 1; b: any = 2; c: any = 3;
  set({ a = null, b = undefined }: any, xs: any): void { this.a = a; this.b = b; [this.c = null] = xs; }
}
const m = new M();
m.set({}, []);
console.log(m.a, m.b, m.c);
";
    assert!(classes(&format!("{TABLE}{literal}{default}")).is_empty());
    // Loops over an `any` and patterns of one, which std gives on as another `any`.
    let walks = "const [first] = held;
for (const x of held[0].p as any) { console.log(x); }
console.log([...held].length, typeof first);
";
    assert!(classes(&format!("{TABLE}{literal}{walks}")).is_empty());
    // A type parameter may be the class.
    let slot =
        "function empty<T>(): T { return undefined as T; }\nconsole.log(empty<Table>() == null);\n";
    assert_eq!(classes(&format!("{TABLE}{literal}{slot}")), ["Table"]);

    let function = "function twice(n: number): number { return 2 * n; }
const f: any = twice;
const p: any = new Proxy(f, {});
console.log(p(2));
const c: any = new Proxy(((n: number) => n) as any, {});
console.log(c(1));
";
    assert!(classes(&format!("{TABLE}{function}")).is_empty());
    let made = "class Other { a = 1; }\nconst p: any = new Proxy(new Other() as any, {});\nconsole.log(p.a);\n";
    assert!(classes(&format!("{TABLE}{made}")).is_empty());
}

#[test]
fn a_target_nothing_tells_counts_every_class() {
    for target in [
        "function wrap(o: any): any { return new Proxy(o, {}); }\nwrap({});\n",
        "interface I { p: f32[] }\nfunction wrap(o: I): any { const all: any = o; return new Proxy(all, {}); }\nwrap(new Table());\n",
        "function wrap<T>(o: T): any { return new Proxy(o as any, {}); }\nwrap(new Table());\n",
    ] {
        assert_eq!(classes(&format!("{TABLE}{target}")), ["Table"], "{target}");
    }
}
