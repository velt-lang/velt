//! An implementation written for another definition of an object type's shape than its values have
//! (sema keeps one for a function field that throws nothing and one for what it is found to
//! throw): every question about the implementation takes the two for one type (#7066).

use velt_sema::hir::{AdtKind, Def, DefId, TyKind};

use super::{lower_ok, std_src::check_src};

#[test]
fn an_implementation_for_a_twin_definition_converts_the_value() {
    let mut p = check_src(
        "interface Hooks { made?: (n: number) => void; mark?: true; }\n\
         const own = { made: (n: number) => { console.log(n); }, more: 1 };\n\
         const held: any = own;\n\
         (held as Hooks).made?.(2);\n",
    );
    let anon = |p: &velt_sema::hir::Program, ty| match p.types.kind(ty) {
        TyKind::Adt(d, args) if args.is_empty() => match &p.defs[d.0 as usize] {
            Def::Adt(a) if a.kind == AdtKind::Anon && a.fields.len() == 2 => Some(*d),
            _ => None,
        },
        _ => None,
    };
    let of_hooks = |p: &velt_sema::hir::Program, i: DefId| match &p.defs[i.0 as usize] {
        Def::Interface(i) => i.name.ends_with("Hooks"),
        _ => false,
    };
    let mut twins = 0;
    for i in 0..p.impls.len() {
        let Some(d) = anon(&p, p.impls[i].ty).filter(|_| of_hooks(&p, p.impls[i].iface)) else {
            continue;
        };
        let twin = DefId(p.defs.len() as u32);
        p.defs.push(p.defs[d.0 as usize].clone());
        p.impls[i].ty = p.types.intern(TyKind::Adt(twin, vec![]));
        twins += 1;
    }
    assert!(twins > 0, "the object type implements no interface");
    let v = lower_ok(&p);
    assert!(
        v.funcs.iter().any(|f| f.symbol.contains("AnyIface")),
        "no conversion from `any`:\n{v}"
    );
}
