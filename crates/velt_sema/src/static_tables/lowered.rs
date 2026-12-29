//! In a compiler with assertions: what [`super::kept`] said of the program holds for the code lowering
//! is given. A place that holds code and is not read there would leave an object that is asked for a
//! static member without it.

use rustc_hash::FxHashSet;

use super::kept::operands;
use crate::ctx::Ctx;
use crate::hir::{
    self, AdtDef, Callee, Def, DefId, EnumDef, Expr, ExprKind as E, ExternFnDef, FieldDef,
    FieldInit, FnDef, GlobalDef, InterfaceDef, Intrinsic,
};

/// What the last look at the checked code found.
pub(crate) struct Said {
    /// The objects of classes that don't answer for their static members, though named: compared only.
    compared: FxHashSet<DefId>,
    /// So is every object `x.constructor` gives.
    read_compared: bool,
}

pub(crate) fn said(cx: &Ctx) -> Said {
    let tables = &cx.objects.static_tables;
    let objects = (cx.objects.class_values.iter())
        .filter(|((class, _), _)| tables.without.contains(class))
        .map(|(_, global)| *global);
    Said {
        compared: objects.collect(),
        read_compared: tables.asks() && !tables.kept_read,
    }
}

impl Said {
    /// Panics where `program` does more with such an object than compare it.
    pub(crate) fn check(&self, program: &hir::Program) {
        if self.compared.is_empty() {
            return;
        }
        let reads = |d: DefId| match program.defs.get(d.0 as usize) {
            Some(Def::Fn(f)) => f.name == velt_common::std_hook!(any_constructor),
            _ => false,
        };
        for (i, def) in program.defs.iter().enumerate() {
            if reads(DefId(i as u32)) {
                continue;
            }
            let mut compared: FxHashSet<*const Expr> = FxHashSet::default();
            code_of(def, &mut |e| {
                let kept = match &e.kind {
                    E::Call {
                        callee: Callee::Intrinsic(Intrinsic::AnyStrictEq),
                        args,
                    } => {
                        args.iter().for_each(|a| operands(a, &mut compared));
                        false
                    }
                    E::Global(g) => self.compared.contains(g),
                    E::Call {
                        callee: Callee::Def(f, _),
                        ..
                    } => self.read_compared && reads(*f),
                    _ => false,
                };
                assert!(
                    !kept || compared.contains(&(e as _)),
                    "ICE: the object of a class taken as only compared is kept by {} at {:?}",
                    name_of(def),
                    e.span
                );
            });
        }
    }
}

fn name_of(def: &Def) -> &str {
    match def {
        Def::Fn(f) => &f.name,
        Def::Global(g) => &g.name,
        Def::Adt(a) => &a.name,
        Def::Interface(i) => &i.name,
        Def::ExternFn(_) | Def::Enum(_) | Def::Absent => "",
    }
}

/// Calls `f` on every expression a definition holds. Each field is named, so a new one that holds code
/// is not forgotten (here, and then in `kept::code_of`).
#[rustfmt::skip]
fn code_of(def: &Def, f: &mut dyn FnMut(&Expr)) {
    let field = |x: &FieldDef, f: &mut dyn FnMut(&Expr)| {
        let FieldDef {
            default, name: _, ty: _, optional: _, private: _, presence: _, hidden: _, cell: _, weak: _,
            declared_only: _,
        } = x;
        default.iter().for_each(|e| crate::visit_ref::exprs_in(e, f));
    };
    match def {
        Def::Fn(FnDef {
            body: hir::Body { block, locals: _ }, name: _, generics: _, params: _, ret: _, is_async: _,
            is_generator: _, self_ty: _, captures: _, shares_captures: _, let_go: _, throws: _, span: _,
        }) => crate::visit_ref::exprs(block, f),
        Def::Global(GlobalDef {
            init, name: _, ty: _, span: _, is_slot: _, c_const: _, c_global: _, weak: _,
        }) => crate::visit_ref::exprs_in(init, f),
        Def::Adt(AdtDef {
            fields, inherited_inits, name: _, kind: _, generics: _, is_copy: _, declared_struct: _,
            c_struct: _, c_type: _, absent: _, private_fields: _, opaque: _, base: _, ctor: _, dispose: _,
            to_string: _, to_json: _, inspect: _, accessors: _, vtable: _, span: _,
        }) => {
            fields.iter().for_each(|x| field(x, f));
            for FieldInit { init, field: _, depth: _, at: _ } in inherited_inits {
                crate::visit_ref::exprs_in(init, f);
            }
        }
        Def::Interface(InterfaceDef { fields, name: _, generics: _, methods: _, span: _ }) => {
            fields.iter().for_each(|x| field(x, f))
        }
        Def::ExternFn(ExternFnDef {
            name: _, symbol: _, params: _, ret: _, is_async: _, host: _, c: _, is_decorator: _, span: _,
        })
        | Def::Enum(EnumDef { name: _, generics: _, variants: _, is_copy: _, is_union: _, span: _ })
        | Def::Absent => {}
    }
}
