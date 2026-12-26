//! An implementation written for another definition of an object type's shape than its values have
//! (sema keeps one for a function field that throws nothing and one for what it is found to
//! throw): every question about the implementation takes the two for one type (#7066).

use velt_sema::hir::{AdtKind, Def, DefId, Program, TyId, TyKind};

use super::{lower_ok, std_src::check_src};

/// A second definition of the object type `ty`, field by field the same; `None` for another type.
fn twin(p: &mut Program, ty: TyId) -> Option<TyId> {
    let TyKind::Adt(d, args) = p.types.kind(ty) else {
        return None;
    };
    let def = p.defs[d.0 as usize].clone();
    if !args.is_empty() || !matches!(&def, Def::Adt(a) if a.kind == AdtKind::Anon) {
        return None;
    }
    p.defs.push(def);
    let d = DefId(p.defs.len() as u32 - 1);
    Some(p.types.intern(TyKind::Adt(d, vec![])))
}

/// The implementations of the interface `Hooks`.
fn of_hooks(p: &Program) -> Vec<usize> {
    let hooks = |i: DefId| matches!(&p.defs[i.0 as usize], Def::Interface(i) if i.name == "Hooks");
    (0..p.impls.len())
        .filter(|&i| hooks(p.impls[i].iface))
        .collect()
}

#[test]
fn an_implementation_for_a_twin_definition_converts_the_value() {
    let mut p = check_src(
        "interface Hooks { made(n: number): void; }\n\
         const own = { made: (n: number) => { console.log(n); }, more: 1 };\n\
         const held: any = own;\n\
         (held as Hooks).made(2);\n",
    );
    let mut twins = 0;
    for i in of_hooks(&p) {
        let ty = p.impls[i].ty;
        if let Some(t) = twin(&mut p, ty) {
            p.impls[i].ty = t;
            twins += 1;
        }
    }
    assert!(twins > 0, "the object type implements no interface");
    let v = lower_ok(&p);
    assert!(
        v.funcs.iter().any(|f| f.symbol.contains("_Ganyiface")),
        "no conversion from `any`:\n{v}"
    );
}

#[test]
fn a_generic_class_implements_its_interface_at_a_twin_definition() {
    let mut p = check_src(
        "type Job = { run: () => void; n: number };\n\
         interface Hooks<T, F> { made(f: F): T; }\n\
         class Box<T> implements Hooks<T, Job> {\n\
           constructor(public v: T) {}\n\
           made(f: Job): T { f.run(); return this.v; }\n\
         }\n\
         function use<H extends Hooks<number, Job>>(h: H): number {\n\
           return h.made({ run: () => {}, n: 1 });\n\
         }\n\
         console.log(use(new Box(2)));\n",
    );
    let mut twins = 0;
    for i in of_hooks(&p) {
        assert_eq!(p.impls[i].generics, 1);
        let job = p.impls[i].iface_args[1];
        let job = twin(&mut p, job).expect("an object type");
        p.impls[i].iface_args[1] = job;
        twins += 1;
    }
    assert_eq!(twins, 1, "the class's implementation");
    lower_ok(&p);
}
