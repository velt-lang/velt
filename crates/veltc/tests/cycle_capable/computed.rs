//! When a build computes the cycle-capable set: on request, or on every pass of a program with
//! the cycle collector.

use super::{has, has_closures, vir_and_stderr, vir_out};

#[test]
fn only_a_build_that_asks_for_the_set_computes_it_and_the_program_is_the_same() {
    // A program without the collector (no class on a cycle of class types) has no
    // code that reads the set: a build computes it only for the report (and the lint), since on
    // every build the analysis cost 2.3% of a debug build's lowering at 10k lines and 8.8% at 100k
    // (#5278). Asking changes nothing in the program.
    let src = "function main() {
                 const handlers: (() => number)[] = [];
                 handlers.push((): number => handlers.length);
                 console.log(handlers[0]());
               }";
    let profile = ("VELT_LOWER_PROFILE", "1");
    let (plain, plain_err) = vir_and_stderr(src, &[profile]);
    let (asked, asked_err) = vir_and_stderr(src, &[profile, ("VELT_DEBUG_COUNTED", "1")]);
    assert!(
        passes(&plain_err, "cycle-capable set not computed") > 0,
        "{plain_err}"
    );
    assert_eq!(
        passes(&plain_err, "cycle-capable set computed"),
        0,
        "{plain_err}"
    );
    assert!(
        passes(&asked_err, "cycle-capable set computed") > 0,
        "{asked_err}"
    );
    assert_eq!(passes(&asked_err, "set not computed"), 0, "{asked_err}");
    let line = (asked_err.lines())
        .find_map(|l| l.strip_prefix("velt: cycle-capable types:"))
        .unwrap_or_else(|| panic!("no cycle-capable types reported:\n{asked_err}"));
    assert!(has_closures(line), "{line}");
    assert_eq!(
        plain, asked,
        "the program's VIR depends on whether the set was asked for"
    );
}

#[test]
fn a_program_with_the_collector_computes_the_set_on_every_build() {
    // A cycle-capable class's allocation, release and free read the set (`Cx::tracked_class`),
    // so a program that has the collector computes it on every pass, asked for or not.
    let src = "class TreeNode {
                 parent: TreeNode | null = null;
                 children: TreeNode[] = [];
                 add(c: TreeNode) { c.parent = this; this.children.push(c); }
               }
               function main() {
                 const root = new TreeNode();
                 const kid = new TreeNode();
                 root.add(kid);
                 console.log(kid.parent === root);
               }";
    let profile = ("VELT_LOWER_PROFILE", "1");
    let (plain, plain_err) = vir_and_stderr(src, &[profile]);
    let (asked, asked_err) = vir_and_stderr(src, &[profile, ("VELT_DEBUG_COUNTED", "1")]);
    assert!(
        passes(&plain_err, "cycle-capable set computed") > 0,
        "{plain_err}"
    );
    assert_eq!(passes(&plain_err, "set not computed"), 0, "{plain_err}");
    let line = (asked_err.lines())
        .find_map(|l| l.strip_prefix("velt: cycle-capable types:"))
        .unwrap_or_else(|| panic!("no cycle-capable types reported:\n{asked_err}"));
    assert!(has(line.trim(), "class TreeNode"), "{line}");
    assert_eq!(
        plain, asked,
        "the program's VIR depends on whether the set was asked for"
    );
}

#[test]
fn a_class_only_on_cycles_the_collector_cannot_walk_is_not_tracked() {
    // The object holds a closure that holds it: a cycle by the types, but a collection does not
    // look into closures, so the class's releases stay plain ones.
    let closure = "class Held { f: (() => number) | null = null; n = 1; }
                   function main() {
                     const h = new Held();
                     const k = h;
                     h.f = () => h.n;
                     console.log(k.n);
                   }";
    let (vir, err) = vir_and_stderr(closure, &[("VELT_DEBUG_COUNTED", "1")]);
    let line = (err.lines())
        .find_map(|l| l.strip_prefix("velt: cycle-capable types:"))
        .unwrap_or_else(|| panic!("no cycle-capable types reported:\n{err}"));
    assert!(line.contains("Held"), "{line}");
    assert!(
        !vir.contains("cycleAdopt"),
        "a class held by a closure only is tracked"
    );
    // With a class whose cycle runs through its own field, that class is tracked, and only it.
    let both = closure
        .replace(
            "class Held",
            "class N { next: N | null = null; }\nclass Held",
        )
        .replace(
            "const k = h;",
            "const k = h; const n = new N(); const m = n; m.next = n;",
        );
    let (vir, _) = vir_and_stderr(&both, &[]);
    assert!(
        vir.contains("cycleAdopt"),
        "a class on a cycle of fields is not tracked"
    );
    let frees = vir.matches("internal _Gcyclefree_").count();
    assert_eq!(frees, 1, "a class held by a closure only is tracked");
}

#[test]
fn a_map_of_dynamic_values_that_may_hold_it_is_tracked() {
    let src = "function main() {
                 const r: Record<string, any> = {};
                 r[\"self\"] = r;
                 const s = r;
                 console.log(Object.keys(s).length);
               }";
    assert!(vir_out(src).contains("cycleAdopt"));
    // One that holds plain values alone is not.
    let plain = src.replace("r[\"self\"] = r;", "r[\"self\"] = 1;");
    assert!(!vir_out(&plain).contains("cycleAdopt"));
}

#[test]
fn a_proxy_is_tracked_only_where_what_it_wraps_may_hold_it() {
    // A proxy's target is older than the proxy, so proxies of proxies close no cycle
    // (bench/proxy/proxy_view_convert.velt: 4.1% of its instructions).
    let src = |fields: &str, link: &str| {
        format!(
            "class Item {{ id = 1; {fields} }}
             function main() {{
               const a = new Item();
               const b = a;
               const p = new Proxy(a, {{}}) as Item;
               const q = p;
               {link}
               console.log(p.id, q.id, b.id);
             }}"
        )
    };
    let (vir, _) = vir_and_stderr(&src("", ""), &[]);
    assert!(
        !vir.contains("_Gcyclefree_"),
        "a proxy of a plain object is tracked"
    );
    let (vir, _) = vir_and_stderr(&src("me: Item | null = null;", "a.me = p;"), &[]);
    for class in ["Item(", "Proxy("] {
        let free = |l: &str| l.contains("internal _Gcyclefree_") && l.contains(class);
        assert!(vir.lines().any(free), "{class} is not tracked");
    }
}

/// The `VELT_LOWER_PROFILE` lines of passes that say `what` about the cycle-capable set.
fn passes(err: &str, what: &str) -> usize {
    (err.lines())
        .filter(|l| l.starts_with("velt-lower: pass ") && l.ends_with(what))
        .count()
}
