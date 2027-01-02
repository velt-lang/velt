//! What a definition says is the same in every program that has it, whatever its numbers, and
//! another when the definition is (`content`).

use rustc_hash::FxHashMap;

use super::super::hir_tests::SRC;
use super::{Aside, Contents};
use crate::hir::{self, Def, DefId, PassMode, Program, TyId, TyKind};
use crate::script_locals::sema_tests::programs;

fn name(d: &Def) -> &str {
    match d {
        Def::Fn(f) => &f.name,
        Def::ExternFn(f) => &f.name,
        Def::Adt(a) => &a.name,
        Def::Enum(e) => &e.name,
        Def::Global(g) => &g.name,
        Def::Interface(i) => &i.name,
        Def::Absent => "",
    }
}

/// A type by its structure, its definitions by name.
fn spell(p: &Program, t: TyId, depth: u32) -> String {
    let kind = p.types.kind(t);
    if depth > 6 {
        return String::new();
    }
    let parts: Vec<String> = (crate::types::children(kind).into_iter())
        .map(|t| spell(p, t, depth + 1))
        .collect();
    let of = match kind {
        TyKind::Adt(d, _) | TyKind::Dyn(d, _) | TyKind::Closure(d) => {
            name(&p.defs[d.0 as usize]).to_string()
        }
        k if parts.is_empty() => format!("{k:?}"),
        k => format!("{:?}", std::mem::discriminant(k)),
    };
    format!("{of}<{}>", parts.join(","))
}

/// The numbers put aside, as what they mean in `p`.
fn meant(p: &Program, aside: &[Aside]) -> Vec<String> {
    let of = |a: &Aside| match a {
        Aside::Def(d) => name(&p.defs[d.0 as usize]).to_string(),
        Aside::Ty(t) => spell(p, *t, 0),
        Aside::At(at) => format!("{}..{}", at.lo, at.hi),
        Aside::File(_) => "file".to_string(),
        Aside::Impl(i) => {
            let i = &p.impls[*i as usize];
            let of = name(&p.defs[i.iface.0 as usize]);
            format!("{of} of {}", spell(p, i.ty, 0))
        }
        Aside::Export(i) => p.c_exports[*i as usize].name.clone(),
        Aside::Slot(i) => {
            let slots = &p.module_state.as_ref().expect("the module state").slots;
            name(&p.defs[slots[*i as usize].0 as usize]).to_string()
        }
    };
    aside.iter().map(of).collect()
}

/// The definitions only one of `p` has under their name, by name.
fn named(p: &Program) -> FxHashMap<&str, DefId> {
    let mut out: FxHashMap<&str, Option<DefId>> = FxHashMap::default();
    for (i, d) in p.defs.iter().enumerate() {
        (out.entry(name(d)).and_modify(|d| *d = None)).or_insert(Some(DefId(i as u32)));
    }
    (out.into_iter())
        .filter_map(|(n, d)| Some((n, d?)))
        .collect()
}

/// Definitions that come before all others of the program.
const BEFORE: &str = "
class AaFirst { items: Map<string, number[]> = new Map(); one(): number { return this.items.size; } }
interface AaSecond { two(a: AaFirst, b: [string, bigint]): Set<string> }
";

/// Made of the program: its classes, each with its text.
const BY_CLASS: &str = "std/lang/hooks/any_text::anyText";

fn on_sema_stack(f: impl FnOnce() + Send) {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(crate::SEMA_STACK_BYTES)
            .spawn_scoped(s, f)
            .expect("test thread")
            .join()
            .expect("compared")
    });
}

#[test]
fn a_definition_says_the_same_in_another_program() {
    // Std's code for the text of an `any` is checked only where a program has one.
    let first = "    const shapes:";
    let held = "    const held: any = [1];\n    console.log(`${held}`);\n";
    let src = SRC.replacen(first, &format!("{held}{first}"), 1);
    let (a, b) = (
        programs::ok_src(&src),
        programs::ok_src(&format!("{src}{BEFORE}")),
    );
    on_sema_stack(|| {
        let (mut ca, mut cb) = (Contents::default(), Contents::default());
        let there = named(&b);
        let mut files = FxHashMap::default();
        let (mut same, mut moved, mut by_class) = (0, 0, false);
        for (n, d) in named(&a) {
            let Some(e) = there.get(n) else { continue };
            let (x, y) = (&a.defs[d.0 as usize], &b.defs[e.0 as usize]);
            let (bytes, aside) = ca.of(x);
            let (other, theirs) = cb.of(y);
            if n == BY_CLASS {
                by_class = true;
                assert!(bytes != other, "`{n}` has an arm for each class");
                continue;
            }
            assert!(bytes == other, "`{n}` says something else:\n{x:?}\n{y:?}");
            moved += usize::from(aside != theirs);
            assert_eq!(meant(&a, aside), meant(&b, theirs), "`{n}`");
            for pair in aside.iter().zip(theirs) {
                if let (Aside::File(f), Aside::File(g)) = pair {
                    assert_eq!(files.entry(*f).or_insert(*g), g, "`{n}`");
                }
            }
            assert!(ca.of_signature(x).0 == cb.of_signature(y).0, "`{n}`");
            same += 1;
        }
        assert!(by_class, "`{BY_CLASS}` is compared");
        assert!(same > 1000, "std's prelude is compared: {same}");
        assert!(moved > 100, "the programs' numbers differ: {moved}");
    });
}

#[test]
fn a_changed_definition_says_something_else() {
    let p = programs::ok_src(SRC);
    let largest = |d: &&Def| name(d).rsplit("::").next() == Some("largest");
    let Some(Def::Fn(f)) = p.defs.iter().find(largest) else {
        panic!("the function `largest`")
    };
    let mut c = Contents::default();
    let mut said = |f: &crate::hir::FnDef| {
        let def = Def::Fn(f.clone());
        let whole = c.of(&def);
        let whole = (whole.0.to_vec(), meant(&p, whole.1));
        let signature = c.of_signature(&def);
        (whole, (signature.0.to_vec(), meant(&p, signature.1)))
    };
    let was = said(f);
    assert_eq!(was, said(f));
    let mut body = f.clone();
    body.body.block.stmts.pop();
    let now = said(&body);
    assert!(now.0 != was.0 && now.1 == was.1, "a body is no signature");
    let mut mode = f.clone();
    mode.params[0].mode = PassMode::Owned;
    let now = said(&mode);
    assert!(now.0 != was.0 && now.1 != was.1);
    let mut ty = f.clone();
    ty.params[0].ty = ty.params[1].ty;
    let now = said(&ty);
    assert!(now.0 != was.0 && now.1 != was.1);
    let mut method = f.clone();
    method.self_ty = Some(f.params[0].ty);
    let now = said(&method);
    assert!(now.0 != was.0 && now.1 != was.1, "a method's receiver");
    let mut shares = f.clone();
    shares.shares_captures = !shares.shares_captures;
    let now = said(&shares);
    assert!(now.0 != was.0 && now.1 != was.1, "shared captures");
    let mut goes = f.clone();
    goes.let_go.push((f.span, f.params[0].local));
    let now = said(&goes);
    assert!(
        now.0 != was.0 && now.1 == was.1,
        "what a `spawn` lets go of"
    );
    let first = f.params[0].local.0 as usize;
    let effects: [fn(&mut hir::LocalDef); 3] = [
        |l| l.mutable = !l.mutable,
        |l| l.boxed = !l.boxed,
        |l| l.weak = !l.weak,
    ];
    for effect in effects {
        let mut kept = f.clone();
        effect(&mut kept.body.locals[first]);
        let now = said(&kept);
        assert!(now.0 != was.0 && now.1 != was.1, "a parameter's local");
    }
}

/// `main` evaluates the initializers of module-level variables by their numbers.
#[test]
fn another_global_at_a_slot_is_said() {
    let programs = ["aa", "bb"].map(|n| {
        programs::ok_src(&format!(
            "let {n} = [1];
function g(): number {{ {n}.push(2); return {n}.length; }}
console.log(g());"
        ))
    });
    let said = programs.each_ref().map(|p| {
        let main = |d: &&Def| name(d).rsplit("::").next() == Some("main");
        let Some(Def::Fn(f)) = p.defs.iter().find(main) else {
            panic!("the function `main`")
        };
        // Only the initialization: the other statements name the variable.
        let mut f = f.clone();
        let inits = |s: &hir::Stmt| format!("{s:?}").contains("InitSlots(");
        f.body.block.stmts.retain(inits);
        assert_eq!(f.body.block.stmts.len(), 1);
        let mut c = Contents::default();
        let (bytes, aside) = c.of(&Def::Fn(f));
        (bytes.to_vec(), meant(p, aside))
    });
    let [a, b] = said;
    assert_ne!(a, b);
    assert!(a.1.iter().any(|n| n.ends_with("aa")), "{:?}", a.1);
}

/// `exportedAddress(f)` names the export by its number.
#[test]
fn another_export_of_a_number_is_said() {
    let said = ["first", "second"].map(|n| {
        let mut p = programs::ok_src("function f(): number { return 1; }\nconsole.log(f());");
        let (def, found) = (p.defs.iter().enumerate())
            .find_map(|(i, d)| match d {
                Def::Fn(f) if f.name.rsplit("::").next() == Some("f") => Some((i, f.clone())),
                _ => None,
            })
            .expect("the function `f`");
        let index = p.c_exports.len() as u128;
        p.c_exports.push(hir::CExport {
            def: DefId(def as u32),
            name: n.to_string(),
            params: vec![],
            ret: hir::CTy::Void,
            first: false,
            span: found.span,
        });
        let expr = |kind| hir::Expr {
            kind,
            ty: found.ret,
            span: found.span,
        };
        let export = expr(hir::ExprKind::Lit(hir::Lit::Int(velt_common::U128::new(
            index,
        ))));
        let mut f = found.clone();
        f.body.block.stmts = vec![hir::Stmt {
            kind: hir::StmtKind::Expr(expr(hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::ExportedAddress),
                args: vec![export],
            })),
            span: f.span,
        }];
        let mut c = Contents::default();
        let (bytes, aside) = c.of(&Def::Fn(f));
        (bytes.to_vec(), meant(&p, aside))
    });
    assert_ne!(said[0], said[1]);
}
