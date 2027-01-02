//! The member slots of the `any` tables in a program sema gave none (`hir::Program::dyn_members`
//! `None`): lowering adds them once a pass builds a call through one (`Boxing::any_members`).
//! Sema leaves them out where only std called by name uses a member of an `any`
//! (`FnCx::note_dyn_members`), so a `"k" in v` there, with no member use in the program's own
//! code, read past the table (#3492). Here the program's own `in` stands for std's: the same
//! program, with sema's answer taken away.

/// `src` checked with std, its `dyn_members` cleared as for a program whose only member use is
/// std's, then lowered, verified and interpreted.
fn run_without_sema_members(src: &str) -> super::interp::Outcome {
    let mut p = super::std_src::check_src(src);
    assert!(
        p.dyn_members.is_some(),
        "the program uses a member of an `any`"
    );
    p.dyn_members = None;
    super::run(&p)
}

#[test]
fn an_in_test_on_an_any_gets_the_has_slot() {
    let src = "\
const v: any = { k: 1 };
console.log(\"k\" in v, \"j\" in v);
";
    let out = run_without_sema_members(src);
    assert_eq!(out.stdout, "true false\n");
}

/// The member slots of `any` tables in the program of `code`, which holds objects of two types as `any`,
/// and what it prints.
fn slots(code: &str) -> (Vec<&'static str>, String) {
    let src = format!(
        "class Row {{ name: string = \"r\"; call(): number {{ return 2; }} }}
const row: any = new Row();
const list: any = [1, 2];
const f: any = (n: number): number => n + 1;
{code}
"
    );
    let p = super::std_src::check_src(&src);
    let v = super::lower_ok(&p);
    let all = ["get", "index", "call", "apply", "set", "has"];
    let has = |s: &&str| {
        let glue = format!("_Gany{s}_3Row");
        v.funcs.iter().any(|f| f.symbol == glue)
    };
    let found = all.into_iter().filter(has).collect();
    (found, super::run(&p).stdout)
}

/// Each slot is there only where the program uses it on some `any`.
#[test]
fn the_tables_have_the_slots_the_program_uses() {
    let none: [&str; 0] = [];
    let prints = |code: &str, slots_: &[&str], out: &str| {
        assert_eq!(slots(code), (slots_.to_vec(), out.to_string()), "{code}");
    };
    prints("console.log(typeof row);", &none, "object\n");
    prints("console.log(row.name);", &["get"], "r\n");
    prints("console.log(list[1]);", &["get", "index"], "2\n");
    prints("console.log(row.call());", &["get", "call"], "2\n");
    prints("console.log(f(1));", &["get", "apply"], "2\n");
}

/// A function nobody calls uses none.
#[test]
fn a_function_nobody_calls_brings_no_member_slots() {
    let (found, out) = slots(
        "export function never(x: any): any { x.name = \"a\"; x(1); return x.name + x[0]; }
console.log(typeof row);",
    );
    assert_eq!((found.len(), out.as_str()), (0, "object\n"), "{found:?}");
}

/// A slot is one glue's in the tables of all types. Code for a value that may be a record reads a slot
/// only records have, also where the optimizer knows that the value is none, and calls what it finds.
#[test]
fn no_slot_is_two_kinds_of_glue() {
    let src = "\
class Row { n = 0; set w(x: number) { this.n = x; } get w(): number { return this.n; } }
const record: Record<string, number> = { a: 1 };
const all: any[] = [new Row(), record, [1, 2], \"s\", (n: number): number => n + 1];
const target: any = new Row();
Reflect.set(all[0], \"w\", 5, target);
for (const x of all) { console.log(typeof x.constructor, typeof x); }
all[1].b = 2;
console.log(target.n, Object.keys(all[1]));
";
    let v = super::lower_ok(&super::std_src::check_src(src));
    let mut slots = std::collections::BTreeMap::<u32, std::collections::BTreeSet<&str>>::new();
    for (at, c) in v.statics.iter().flat_map(|s| &s.relocs) {
        let super::vir::Const::Func(f) = c else {
            continue;
        };
        let symbol = &v.funcs[f.0 as usize].symbol;
        if let Some((glue, _)) = symbol.strip_prefix("_Gany").and_then(|s| s.split_once('_')) {
            slots.entry(*at).or_default().insert(glue);
        }
    }
    let has = |glue: &str| slots.values().any(|s| s.contains(glue));
    assert!(has("getnamed") && has("accessor"), "{slots:?}");
    for (at, glues) in &slots {
        assert_eq!(glues.len(), 1, "byte {at} of the tables: {glues:?}");
    }
}
