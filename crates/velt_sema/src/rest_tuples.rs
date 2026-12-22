//! Function types whose rest parameter is a tuple a call may leave elements of (`...rest: [b?:
//! B]`, also a branch of a conditional type: sigx's `FetchHandler`), which `resolve` makes generic
//! function types with a rest form (`crate::generic_fns`).

use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::hir::TyId;
use crate::resolve::TyEnv;

impl Ctx<'_> {
    /// Function type `t` (`(a: A, ...rest: R) => T`).
    pub(crate) fn resolve_function_type(&mut self, t: &ast::TypeExpr, env: &TyEnv) -> TyId {
        let ast::TypeExprKind::Function {
            params,
            ret,
            throws,
            rest,
        } = &t.kind
        else {
            panic!("ICE: resolve_function_type of a type that is not a function type");
        };
        // A rest parameter a call may leave out (`...p: [p?: P]`, also decided by the type
        // arguments: `undefined extends P ? [p?: P] : [p: P]`): a generic function type without
        // type parameters of its own, whose function sees the arguments a call passed
        // (`crate::generic_fns`, rest forms).
        if *rest && params.last().is_some_and(decided_rest) {
            return self.resolve_generic_fn(&[], &rest_by_count(t), env, t.span);
        }
        self.resolve_fn_type(params, *rest, ret, throws.as_deref(), env, t.span)
    }
}

/// Is `t`, written as a function type's rest parameter, a tuple whose last elements a call may
/// leave out (`[a: A, b?: B]`), also as a branch of a conditional type the type arguments decide
/// (`undefined extends P ? [p?: P] : [p: P]`)? A plain function type can't say how many
/// arguments a call passed; one whose rest the type arguments decide among fixed tuples is one
/// at each instantiation, as before.
pub(crate) fn decided_rest(t: &ast::TypeExpr) -> bool {
    match &t.kind {
        ast::TypeExprKind::Conditional(c) => decided_rest(&c.then) || decided_rest(&c.else_),
        ast::TypeExprKind::Tuple { elems: ts, .. } => ts
            .iter()
            .any(|e| matches!(e.kind, ast::TypeExprKind::TupleOptional(_))),
        _ => false,
    }
}

/// Function type `t` (whose rest parameter is [`decided_rest`]) with each tuple of that rest
/// parameter that has optional elements written as the union of the tuples a call may pass:
/// `[a: A, b?: B]` is `[A] | [A, B]`, whose member a call takes by its number of arguments
/// (`FnCx::rest_form_args`), also in the branches of a conditional type.
pub(crate) fn rest_by_count(t: &ast::TypeExpr) -> ast::TypeExpr {
    let mut t = t.clone();
    if let ast::TypeExprKind::Function { params, .. } = &mut t.kind {
        if let Some(last) = params.last_mut() {
            *last = tuples_by_count(last);
        }
    }
    t
}

fn tuples_by_count(t: &ast::TypeExpr) -> ast::TypeExpr {
    use ast::TypeExprKind as K;
    let kind = match &t.kind {
        K::Conditional(c) => {
            let mut c = c.clone();
            c.then = tuples_by_count(&c.then);
            c.else_ = tuples_by_count(&c.else_);
            K::Conditional(c)
        }
        K::Tuple {
            elems: ts,
            readonly,
        } => {
            let Some(first) = ts
                .iter()
                .position(|e| matches!(e.kind, K::TupleOptional(_)))
            else {
                return t.clone();
            };
            let elems: Vec<ast::TypeExpr> = (ts.iter())
                .map(|e| match &e.kind {
                    K::TupleOptional(inner) => (**inner).clone(),
                    _ => e.clone(),
                })
                .collect();
            // An element after an optional one that isn't optional is TypeScript's error too
            // (TS1257): left to the tuple's own check.
            if ts[first..]
                .iter()
                .any(|e| !matches!(e.kind, K::TupleOptional(_)))
            {
                return t.clone();
            }
            let members = (first..=elems.len())
                .map(|n| ast::TypeExpr {
                    kind: K::Tuple {
                        elems: elems[..n].to_vec(),
                        readonly: *readonly,
                    },
                    span: t.span,
                })
                .collect();
            K::Union(members)
        }
        _ => return t.clone(),
    };
    ast::TypeExpr { kind, span: t.span }
}
