//! Generic arrow functions (`<T>(x: T): T => x`, or `<T,>` as `.tsx` spells it): a
//! `const f = <T>(x: T): R => body;` with typed parameters is checked as the generic function
//! `function f<T>(x: T): R { return body; }` (same spans; at module level with the same
//! `export`, in a body as a nested function, see [`local`]). Without a return type, the
//! function infers it from its body like any other (`collect::ret_infer`). The syntax is rewritten
//! before collection, so every later pass sees an ordinary generic function. Generic arrows
//! anywhere else are reported by `body::expr::closure` (a closure value has one type; Velt has
//! no generic function values). A constant of a generic function type (`const id: Id = (x) =>
//! x;`) is a generic function the same way ([`typed`]). Likewise a module-level
//! `const g = function* (...) { ... };` is the generator function `function* g(...) { ... }`,
//! and a module-level arrow (or function expression) constant with a rest parameter and typed
//! parameters, `const f = (...xs: T[]) => body;`, the function `function f(...xs: T[]) { return body; }`: a function value cannot take
//! rest arguments yet (#943), a function can. Local ones stay closures (a nested function
//! cannot capture locals), which `body::expr::closure` reports. An arrow constant naming
//! itself becomes a function too, at module level and in bodies, and so do the constants of a
//! module that call each other ([`recursive`]).

mod local;
mod recursive;
mod typed;

pub(crate) use typed::named_by;

pub(crate) use typed::subst as subst_names;

use rustc_hash::FxHashSet;

use velt_common::Span;
use velt_syntax::ast;

use crate::SourceModule;

/// The modules with their generic arrow constants rewritten into functions.
pub(crate) struct Lifted {
    /// Every module, with its generic arrow constants rewritten.
    pub modules: Vec<SourceModule>,
    /// Name spans of the functions made from local (non-module-level) generic arrows.
    pub local_fns: FxHashSet<Span>,
    /// Name spans of every function made from a generic arrow, module-level ones included.
    pub all_fns: FxHashSet<Span>,
    /// Name spans of the local ones made inside unsafe code, whose bodies stay unsafe code.
    pub unsafe_fns: FxHashSet<Span>,
}

/// What [`lift`] finds in one module.
struct Scanned {
    /// Per item: does it declare a local one?
    has: Vec<bool>,
    /// The items that are arrow constants naming themselves, or in a cycle of them.
    cyclic: FxHashSet<usize>,
    /// Is anything in it rewritten?
    any: bool,
    /// The names asked of the program's generic function types ([`typed::named_by`]).
    named: Vec<String>,
}

/// The modules with their liftable generic arrow constants rewritten into functions, or `None`
/// when no module has one (the common case: nothing is copied).
pub(crate) fn lift(modules: &[SourceModule], looks: &crate::to_rewrite::Looks) -> Option<Lifted> {
    let types = typed::GenericFnTypes::new(modules);
    // Which items declare a local one: only those are rewritten (the rewriter's scope analysis
    // of a whole function is not run for the rest of the program).
    // Each module scanned on its own (`crate::par`).
    let work: Vec<_> = modules
        .iter()
        .enumerate()
        .map(|(k, m)| (k, m, ()))
        .collect();
    // What it reads of other modules is what a constant's type names, when that may be a generic
    // function type.
    let look = looks.of("look: generic_arrows", modules);
    let own = |s: &Scanned| s.named.iter().all(|n| !types.may_name(n));
    let scanned = crate::kept_scans::map_while("generic_arrows", &work, own, |&(k, m, ())| {
        let named = &look[k].constant_types;
        if !look[k].fn_constant && !named.iter().any(|n| types.may_name(n)) {
            return Scanned {
                has: vec![],
                cyclic: FxHashSet::default(),
                any: false,
                named: named.clone(),
            };
        }
        let asked = std::cell::RefCell::new(vec![]);
        let has: Vec<bool> = (m.ast.items.iter())
            .map(|i| local::item_has_asking(i, &types, k, &asked))
            .collect();
        // Std declares its functions as functions.
        let cyclic = match m.is_std {
            true => FxHashSet::default(),
            false => recursive::calling_each_other(&m.ast),
        };
        let any = has.contains(&true)
            || !cyclic.is_empty()
            || (m.ast.items.iter()).any(|i| as_function(i, k, &types, false).is_some());
        let top = m.ast.items.iter().filter_map(|i| match &i.kind {
            ast::ItemKind::Var(v) => typed::named_by(v).map(str::to_string),
            _ => None,
        });
        asked.borrow_mut().extend(top);
        Scanned {
            has,
            cyclic,
            any,
            named: asked.into_inner(),
        }
    });
    let any = scanned.iter().any(|s| s.any);
    if !any {
        return None;
    }
    // Kept as it is made: with a new tree every later scan would read the module again.
    let work: Vec<_> = (modules.iter().enumerate())
        .filter(|(k, _)| scanned[*k].any)
        .map(|(k, m)| (k, m, ()))
        .collect();
    let holds = |m: &Made| {
        let fixed = |(name, was): &(String, bool)| types.fixed_name(m.index, name) == *was;
        m.named.iter().all(|n| !types.may_name(n)) && m.fixed.iter().all(fixed)
    };
    let made = crate::kept_scans::map_while("generic_arrows: made", &work, holds, |&(k, m, ())| {
        lift_module(k, m, &scanned[k], &types)
    });
    let mut out = modules.to_vec();
    for m in &made {
        out[m.index] = m.module.clone();
    }
    let modules = out;
    let unsafe_fns = made
        .iter()
        .flat_map(|m| m.unsafe_fns.iter().copied())
        .collect();
    let local_fns: FxHashSet<Span> = made
        .iter()
        .flat_map(|m| m.local_fns.iter().copied())
        .collect();
    let module_fns = made.iter().flat_map(|m| m.module_fns.iter().copied());
    let all_fns = local_fns.iter().copied().chain(module_fns).collect();
    Some(Lifted {
        modules,
        local_fns,
        all_fns,
        unsafe_fns,
    })
}

/// A module [`lift`] rewrote.
struct Made {
    index: usize,
    module: SourceModule,
    /// The name spans of the functions made of local constants, of those in unsafe code, and of
    /// the module's own.
    local_fns: Vec<Span>,
    unsafe_fns: Vec<Span>,
    module_fns: Vec<Span>,
    /// What was asked of the program's types: [`Scanned::named`], `Rewriter::fixed`.
    named: Vec<String>,
    fixed: Vec<(String, bool)>,
}

fn lift_module(k: usize, m: &SourceModule, s: &Scanned, types: &typed::GenericFnTypes) -> Made {
    let mut locals = local::Rewriter::new(types);
    locals.module = k;
    let mut module_fns = vec![];
    let mut lift_item = |j: usize, i: &ast::Item| {
        let (mut i, has) = match as_function(i, k, types, s.cyclic.contains(&j)) {
            Some(f) => {
                if let ast::ItemKind::Function(f) = &f.kind {
                    if !f.sig.is_generator {
                        module_fns.push(f.sig.name.span);
                    }
                }
                let has = local::item_has_local(&f, types, k);
                (f, has)
            }
            None => (i.clone(), s.has[j]),
        };
        if has {
            locals.item(&mut i);
        }
        i
    };
    let items = (m.ast.items.iter().enumerate())
        .map(|(j, i)| lift_item(j, i))
        .collect();
    Made {
        index: k,
        module: m.with_items(items),
        local_fns: locals.lifted,
        unsafe_fns: locals.unsafe_lifted,
        module_fns,
        named: s.named.clone(),
        fixed: locals.fixed,
    }
}

/// A module-level `const f = <T>(x: T): R => body;` as `function f<T>(x: T): R { return body; }`
/// (`: R` only when the arrow has it); likewise a constant of a generic function type
/// ([`typed`]) of module `module`, and an arrow constant naming itself or in a cycle of them
/// (`cyclic`, [`recursive`]).
fn as_function(
    item: &ast::Item,
    module: usize,
    types: &typed::GenericFnTypes,
    cyclic: bool,
) -> Option<ast::Item> {
    let ast::ItemKind::Var(v) = &item.kind else {
        return None;
    };
    let f = generator_function(v)
        .or_else(|| arrow_function(v))
        .or_else(|| {
            types
                .may_declare(v)
                .then(|| typed::typed_function(v, module, types))
                .flatten()
        })
        .or_else(|| lifted_arrow(v, true))
        .or_else(|| match cyclic {
            true => recursive::plain_arrow(v),
            false => recursive::recursive_arrow(v),
        })?;
    Some(ast::Item {
        kind: ast::ItemKind::Function(f),
        exported: item.exported,
        span: item.span,
    })
}

/// `const g = function* (...): R { ... };` as `function* g(...): R { ... }` (also `async`):
/// at module level a generator expression is a declaration under the constant's name.
fn generator_function(v: &ast::VarDecl) -> Option<ast::FnDecl> {
    let ast::PatternKind::Ident(name) = &v.pattern.kind else {
        return None;
    };
    if v.kind != ast::VarKind::Const || v.ty.is_some() {
        return None;
    }
    let ast::ExprKind::Function(d) = &v.init.as_ref()?.kind else {
        return None;
    };
    if !d.sig.is_generator {
        return None;
    }
    let mut d = (**d).clone();
    d.sig.name = name.clone();
    Some(d)
}

/// The function a generic arrow constant `v` declares, if it is one with typed parameters.
fn arrow_function(v: &ast::VarDecl) -> Option<ast::FnDecl> {
    lifted_arrow(v, false)
}

/// The function an arrow (or function expression) constant `v` declares: with `rest`, a
/// non-generic one with a rest parameter and typed parameters (`const f = (...xs: T[]) => …`,
/// module level only, see the module docs), else a generic one with typed parameters and no
/// rest parameter.
fn lifted_arrow(v: &ast::VarDecl, rest: bool) -> Option<ast::FnDecl> {
    let ast::PatternKind::Ident(name) = &v.pattern.kind else {
        return None;
    };
    if v.kind != ast::VarKind::Const || v.ty.is_some() {
        return None;
    }
    let ast::ExprKind::Arrow {
        type_params,
        params,
        ret,
        throws,
        body,
        is_async,
    } = &v.init.as_ref()?.kind
    else {
        return None;
    };
    let wanted = match rest {
        true => type_params.is_empty() && params.iter().any(|p| p.rest),
        false => !type_params.is_empty(),
    };
    if !wanted {
        return None;
    }
    let params = params
        .iter()
        .map(|p| {
            let ty = p.ty.clone().filter(|_| rest || !p.rest)?;
            // As a declared rest parameter: no arguments left over is an empty array.
            let default = match p.rest {
                true => Some(ast::Expr {
                    id: ast::NodeId(u32::MAX),
                    kind: ast::ExprKind::Array(vec![]),
                    span: Span::new(ty.span.file, ty.span.hi, ty.span.hi),
                }),
                false => p.default.clone(),
            };
            Some(ast::Param {
                span: p.name.span.to(ty.span),
                name: p.name.clone(),
                pattern: p.pattern.clone(),
                ty,
                default,
                decorators: vec![],
                optional: p.optional,
                rest: p.rest,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let body = match body {
        ast::ArrowBody::Block(b) => b.clone(),
        ast::ArrowBody::Expr(e) => ast::Block {
            stmts: vec![ast::Stmt {
                kind: ast::StmtKind::Return(Some((**e).clone())),
                span: e.span,
            }],
            span: e.span,
        },
    };
    let sig = ast::FnSig {
        name: name.clone(),
        generics: type_params.clone(),
        params,
        ret: ret.clone(),
        throws: throws.clone(),
        is_async: *is_async,
        is_unsafe: false,
        is_decorator: false,
        decorators: vec![],
        generator: None,
        host: None,
        c: None,
        is_generator: false,
        this_param: None,
        span: v.span,
    };
    Some(ast::FnDecl {
        sig,
        body: body.into(),
        overloads: vec![],
    })
}

#[cfg(test)]
mod tests {
    use velt_common::FileId;

    use super::*;

    fn lifted(src: &str) -> Option<ast::ItemKind> {
        let (ast, d) = velt_syntax::parse_file(FileId(0), src);
        assert!(d.is_empty(), "{d:?}");
        let m = SourceModule {
            path: "main".into(),
            is_std: false,
            package: None,
            worker_class: Default::default(),
            extra: false,
            file: FileId(0),
            ast: ast.into(),
            imports: Default::default(),
            jsx_runtime: None,
            lazy_bodies: Default::default(),
        };
        lift(&[m], &Default::default()).map(|l| l.modules[0].ast.items[0].kind.clone())
    }

    #[test]
    fn lifts_typed_module_level_generic_arrows() {
        let Some(ast::ItemKind::Function(f)) = lifted("export const id = <T,>(x: T): T => x;")
        else {
            panic!("not lifted");
        };
        assert_eq!(f.sig.name.name, "id");
        assert_eq!(f.sig.generics.len(), 1);
        assert!(matches!(
            f.body.stmts[0].kind,
            ast::StmtKind::Return(Some(_))
        ));
    }

    #[test]
    fn lifts_generic_arrows_without_a_return_type() {
        let Some(ast::ItemKind::Function(f)) = lifted("const id = <T,>(x: T) => x;") else {
            panic!("not lifted");
        };
        assert!(f.sig.ret.is_none());
    }

    #[test]
    fn lifts_module_level_arrows_with_rest_parameters() {
        let src = "const f = (s: string, ...xs: readonly number[]) => xs.length;";
        let Some(ast::ItemKind::Function(f)) = lifted(src) else {
            panic!("not lifted");
        };
        assert!(f.sig.generics.is_empty());
        assert!(!f.sig.params[0].rest && f.sig.params[1].rest);
        // No arguments left over: an empty array, as for a declared rest parameter.
        assert!(matches!(
            f.sig.params[1].default.as_ref().map(|d| &d.kind),
            Some(ast::ExprKind::Array(xs)) if xs.is_empty()
        ));
        let src = "export const g = function (...xs: Nums) { return xs; };";
        assert!(matches!(lifted(src), Some(ast::ItemKind::Function(_))));
        // Untyped parameters, or a local one (it could capture locals), stay closures.
        assert!(lifted("const f = (a, ...xs: number[]) => a;").is_none());
        assert!(lifted("function f() { const g = (...xs: number[]) => xs; }").is_none());
    }

    #[test]
    fn lifts_constants_of_generic_function_types() {
        let fn_of = |src: &str, at: usize| {
            let (ast, d) = velt_syntax::parse_file(FileId(0), src);
            assert!(d.is_empty(), "{d:?}");
            let m = SourceModule {
                path: "main".into(),
                is_std: false,
                package: None,
                worker_class: Default::default(),
                extra: false,
                file: FileId(0),
                ast: ast.into(),
                imports: Default::default(),
                jsx_runtime: None,
                lazy_bodies: Default::default(),
            };
            let l = lift(&[m], &Default::default())?;
            match l.modules[0].ast.items[at].kind.clone() {
                ast::ItemKind::Function(f) => Some(f),
                _ => None,
            }
        };
        let f = fn_of("const id: <T>(x: T) => T = (x) => x;", 0).expect("lifted");
        assert_eq!((f.sig.generics.len(), f.sig.params.len()), (1, 1));
        assert!(f.sig.ret.is_some());
        // Through a generic alias; the arrow takes fewer parameters than the type.
        let src = "type P<K> = <V>(k: K, v: V) => K; const p: P<string> = (k) => k;";
        let f = fn_of(src, 1).expect("lifted");
        assert_eq!(f.sig.params.len(), 2);
        assert_eq!(f.sig.params[1].name.name, "#arg1");
        // A value asserted to the type is one made once (`body::expr::fn_casts`), not lifted.
        assert!(fn_of("const mk = Symbol as unknown as <T>(d: string) => T;", 0).is_none());
        // Other initializers, `let`, and non-generic types stay as they are.
        assert!(fn_of("type Id = <T>(x: T) => T; const h: Id = [f][0];", 1).is_none());
        assert!(fn_of("type Id = <T>(x: T) => T; let g: Id = (x) => x;", 1).is_none());
        assert!(fn_of("const n: (x: number) => number = (x) => x;", 0).is_none());
    }

    #[test]
    fn leaves_other_constants_alone() {
        assert!(lifted("const id = <T,>(x): T => x;").is_none());
        assert!(lifted("const f = (x: i64): i64 => x;").is_none());
        assert!(lifted("const n = 1;").is_none());
    }

    #[test]
    fn lifts_local_generic_arrows_in_blocks_and_arrow_bodies() {
        let src = "function f() { if (true) { const id = <T,>(x: T): T => x; } \
                   const g = () => { const one = <T,>(xs: T[]): T => xs[0]; }; let k = 1; }";
        let Some(ast::ItemKind::Function(f)) = lifted(src) else {
            panic!("not a function");
        };
        let ast::StmtKind::If { then, .. } = &f.body.stmts[0].kind else {
            panic!("not an if");
        };
        assert!(matches!(then.stmts[0].kind, ast::StmtKind::Item(_)));
        let ast::StmtKind::Var(g) = &f.body.stmts[1].kind else {
            panic!("not a var");
        };
        let Some(ast::ExprKind::Arrow {
            body: ast::ArrowBody::Block(b),
            ..
        }) = g.init.as_ref().map(|e| &e.kind)
        else {
            panic!("not an arrow");
        };
        assert!(matches!(b.stmts[0].kind, ast::StmtKind::Item(_)));
        assert!(matches!(f.body.stmts[2].kind, ast::StmtKind::Var(_)));
    }

    #[test]
    fn leaves_bodies_without_generic_arrows_alone() {
        assert!(lifted("function f() { let id = <T,>(x: T): T => x; }").is_none());
        assert!(lifted("function f() { const id = <T,>(x) => x; }").is_none());
        assert!(lifted("function f() { const g = (x: i64): i64 => x; }").is_none());
    }

    #[test]
    fn copies_nothing_for_constants_only_named_like_a_generic_function_type() {
        // An alias of a function type somewhere collects the aliases; a local constant whose
        // annotation names an alias of another named type (`Kind`, `Cell<E>`) is no generic
        // function, and nothing is lifted: the program is not copied (#1950).
        let src = "type Cb = (x: number) => void; type Kind_ = \"a\" | \"b\"; type Kind = Kind_;
                   type Cell<E> = Map<string, E>;
                   function f(t: number) { const k: Kind = t == 0 ? \"a\" : \"b\"; \
                   const c: Cell<number> = new Map<string, number>(); console.log(k, c.size); }";
        assert!(lifted(src).is_none());
        // One of a generic function type through an alias of an alias still is.
        let src = "function f() { const id: Same = (x) => x; console.log(id(1)); }
                   type Id = <T>(x: T) => T; type Same = Id;";
        let Some(ast::ItemKind::Function(f)) = lifted(src) else {
            panic!("not lifted: {src}");
        };
        assert!(matches!(f.body.stmts[0].kind, ast::StmtKind::Item(_)));
    }
}
