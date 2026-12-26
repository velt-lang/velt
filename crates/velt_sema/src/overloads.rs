//! TypeScript-form overloads (https://veltlang.com/docs/reference/functions/ "Overloads"): bodiless signatures
//! written before one implementation (`ast::FnDecl::overloads`).
//!
//! Before collection, each signature `k` of a function or method `f` becomes a function or
//! method of its own, named `f#k` (no source name contains `#` after its first character),
//! whose body calls the implementation with its parameters: `return f(a, b, ...rest);`. Every
//! later pass sees ordinary declarations. Imports and re-exports of `f` bring the `f#k` along
//! under the same alias.
//!
//! A call `f(args)` (`body::expr::overload_call`) tries `f#0`, `f#1`, ... in order, as `tsc`
//! does, and calls the first that accepts the arguments; when none does it reports TS2769. The
//! implementation is only called from its signatures' bodies. A signature's result may be
//! narrower than the implementation's (`A` out of `A | B`): the body converts it with a check
//! of the union member (`return_stmt` in `body::stmt`). Errors in a signature's body mean the
//! signature doesn't fit the implementation (TS2394): they are reported as that.
//!
//! A value use of `f` (`const g = f`) is the implementation.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::SourceModule;

/// The name of signature `k` of `name`.
pub(crate) fn sig_name(name: &str, k: usize) -> String {
    format!("{name}#{k}")
}

/// `Some(name)` when `def_name` (a function's or method's own name) is a signature of `name`'s
/// overload set.
pub(crate) fn sig_of(def_name: &str) -> Option<&str> {
    let (base, k) = def_name.get(1..)?.rsplit_once('#')?;
    let base = &def_name[..base.len() + 1];
    (!k.is_empty() && k.bytes().all(|b| b.is_ascii_digit())).then_some(base)
}

/// The modules after the rewrite, with what the checker needs to know about it.
pub(crate) struct Rewritten {
    pub modules: Vec<SourceModule>,
    /// The span of every signature (and of its body's statements) with the span of its name:
    /// an error there is TS2394, reported at the name.
    pub sig_spans: FxHashMap<Span, Span>,
    /// The signatures that TypeScript may accept only because it compares them with their
    /// implementation with the type parameters as `any` (`crate::overload_erasure`).
    pub generic_sigs: FxHashSet<Span>,
    /// Names of overloaded methods (a method call with one of them may need resolving).
    pub methods: FxHashSet<String>,
    /// The names among them of std's; `None` when std has no overloads at all.
    pub std_methods: Option<FxHashSet<String>>,
    /// The implementation parameters signatures pass adapters for (`crate::overload_adapter`).
    pub adapted: FxHashSet<crate::overload_adapter::Adapted>,
}

/// The modules with their overload signatures made functions, or `None` when there are none
/// (the common case: nothing is copied).
pub(crate) fn rewrite(modules: &[SourceModule]) -> Option<Rewritten> {
    let own = crate::kept_scans::each("overloads", modules, |_, m| Own::of(&m.ast));
    if !own.iter().any(|o| o.any) {
        return None;
    }
    let sets = exported_sets(modules, &own);
    let classes: Classes = (own.iter())
        .flat_map(|o| o.classes.iter().cloned())
        .collect();
    let mut out = Rewritten {
        modules: vec![],
        sig_spans: FxHashMap::default(),
        generic_sigs: FxHashSet::default(),
        methods: FxHashSet::default(),
        std_methods: None,
        adapted: FxHashSet::default(),
    };
    for (m, own) in modules.iter().zip(&own) {
        // Apart, to tell std's overloaded methods from the program's.
        let others = std::mem::take(&mut out.methods);
        if m.is_std && own.any {
            out.std_methods.get_or_insert_default();
        }
        let local: FxHashMap<String, usize> =
            own.fns.iter().map(|(n, k, _)| (n.clone(), *k)).collect();
        // Items without overloads that import none stay as they are.
        let target = |imp: &ast::Import| match imp.from.is_empty() {
            true => Some(&local),
            false => (m.imports.iter())
                .find(|(spec, _)| *spec == imp.from)
                .and_then(|(_, path)| sets.get(path)),
        };
        let imported = |imp: &ast::Import| {
            target(imp).is_some_and(|t| imp.names.iter().any(|n| t.contains_key(&n.name.name)))
        };
        if !own.any && !own.imports(m).any(|(_, imp)| imported(imp)) {
            out.methods.extend(others);
            out.modules.push(m.clone());
            continue;
        }
        let mut items = vec![];
        for item in &m.ast.items {
            let mut item = item.clone();
            match &mut item.kind {
                ast::ItemKind::Function(f) if !f.overloads.is_empty() => {
                    for (k, sig) in std::mem::take(&mut f.overloads).into_iter().enumerate() {
                        out.sig_spans.insert(sig.span, sig.name.span);
                        if crate::overload_erasure::erasure_fits(&sig, &f.sig) {
                            out.generic_sigs.insert(sig.name.span);
                        }
                        note_adapted(&mut out, &sig, &f.sig);
                        let decl = signature_fn(sig, k, &f.sig.name.name, false, &f.sig);
                        items.push(ast::Item {
                            kind: ast::ItemKind::Function(decl),
                            exported: item.exported,
                            span: item.span,
                        });
                    }
                }
                ast::ItemKind::Class(d) | ast::ItemKind::Struct(d) => {
                    let base = d.extends.as_ref().and_then(type_name);
                    methods(&mut d.methods, base, &classes, &mut out);
                }
                ast::ItemKind::Extend(x) => methods(&mut x.methods, None, &classes, &mut out),
                ast::ItemKind::Interface(d) => crate::iface_overloads::rewrite(d, &mut out),
                ast::ItemKind::Import(imp) => {
                    if let Some(target) = target(imp) {
                        add_sig_names(&mut imp.names, target);
                    }
                }
                _ => {}
            }
            items.push(item);
        }
        if let Some(std) = out.std_methods.as_mut().filter(|_| m.is_std) {
            std.extend(out.methods.iter().cloned());
        }
        out.methods.extend(others);
        out.modules.push(m.with_items(items));
    }
    Some(out)
}

/// Notes in `cx` what [`rewrite`] found: std's alone in std's stage of a check by units
/// (`units::Stage::Std`), whose unit then serves every program, and the program's with them in
/// the app's. `facts` are std's when its modules may be stubs (`units::std_facts`).
pub(crate) fn note(
    cx: &mut Ctx,
    found: Option<&Rewritten>,
    facts: Option<&crate::units::std_facts::StdFacts>,
) {
    let names = match found {
        Some(o) if cx.units_stage == crate::units::Stage::Std => o.std_methods.as_ref(),
        Some(o) => Some(&o.methods),
        None => None,
    };
    if let Some(names) = names {
        cx.has_overloads = true;
        cx.overloaded_methods.extend(names.iter().cloned());
    }
    if let Some(f) = facts {
        cx.has_overloads |= f.has_overloads;
        cx.overloaded_methods.extend(f.methods.iter().cloned());
    }
}

/// Can the program's own modules change what [`rewrite`] makes of std's (`units::disk`)? A
/// class's signatures are found by its name alone ([`Classes`]): so when a module
/// outside std declares a class of a name std's rewrite looks up ([`std_lookups`]; `lookups`
/// when std's modules may be stubs, `units::std_facts`). Its overloads don't: a call std makes
/// takes the signatures of a std function or class, whatever the program's are named.
pub(crate) fn reaches_std(modules: &[SourceModule], lookups: Option<&FxHashSet<String>>) -> bool {
    fn class(i: &ast::Item) -> Option<&str> {
        match &i.kind {
            ast::ItemKind::Class(d) => Some(d.name.name.as_str()),
            _ => None,
        }
    }
    let named: FxHashSet<&str> = (modules.iter().filter(|m| !m.is_std))
        .flat_map(|m| m.ast.items.iter().filter_map(class))
        .collect();
    if named.is_empty() {
        return false;
    }
    match lookups {
        Some(l) => l.iter().any(|n| named.contains(n.as_str())),
        None => std_lookups(modules)
            .iter()
            .any(|n| named.contains(n.as_str())),
    }
}

/// The class names [`rewrite`] looks up while it rewrites std's modules: along the base chain
/// ([`base_has_signature`]) of each std class with an overloaded `override` method, every name
/// visited, the first one std declares no class for included. A program class of any other name
/// leaves std's rewrite as it is, even when std has a class of that name: the program's entry in
/// [`Classes`] is only read through a lookup of its name.
pub(crate) fn std_lookups(modules: &[SourceModule]) -> FxHashSet<String> {
    let std: Vec<&SourceModule> = modules.iter().filter(|m| m.is_std).collect();
    // A class's bases by name: two std classes of one name may each be the entry a lookup finds,
    // so the walk follows both.
    let mut bases: FxHashMap<&str, Vec<String>> = FxHashMap::default();
    for item in std.iter().flat_map(|m| &m.ast.items) {
        if let ast::ItemKind::Class(d) = &item.kind {
            if let Some(b) = d.extends.as_ref().and_then(type_name) {
                bases.entry(d.name.name.as_str()).or_default().push(b);
            }
        }
    }
    let mut seen = FxHashSet::default();
    for item in std.iter().flat_map(|m| &m.ast.items) {
        let ast::ItemKind::Class(d) = &item.kind else {
            continue;
        };
        let walks = d
            .methods
            .iter()
            .any(|m| m.is_override && !m.decl.overloads.is_empty());
        let Some(first) = d.extends.as_ref().and_then(type_name).filter(|_| walks) else {
            continue;
        };
        let mut todo = vec![first];
        while let Some(name) = todo.pop() {
            if seen.insert(name.clone()) {
                todo.extend(bases.get(name.as_str()).into_iter().flatten().cloned());
            }
        }
    }
    seen
}

fn has_overloads(item: &ast::Item) -> bool {
    match &item.kind {
        ast::ItemKind::Function(f) => !f.overloads.is_empty(),
        ast::ItemKind::Class(d) | ast::ItemKind::Struct(d) => {
            d.methods.iter().any(|m| !m.decl.overloads.is_empty())
        }
        ast::ItemKind::Extend(x) => x.methods.iter().any(|m| !m.decl.overloads.is_empty()),
        ast::ItemKind::Interface(d) => crate::iface_overloads::has_overloads(d),
        _ => false,
    }
}

/// Per class name, what [`Class`] says of it.
type Classes = FxHashMap<String, Class>;

/// The number of signatures of each of a class's overloaded methods, and the name of its base class.
type Class = (FxHashMap<String, usize>, Option<String>);

/// What one module has of overloads and of what may bring them.
struct Own {
    /// Does an item have overloads ([`has_overloads`])?
    any: bool,
    /// Its overloaded functions: the name, the number of signatures, and is it exported?
    fns: Vec<(String, usize, bool)>,
    /// Its classes, for [`Classes`].
    classes: Vec<(String, Class)>,
    /// Where its imports are.
    imports: Vec<usize>,
}

impl Own {
    fn of(module: &ast::Module) -> Own {
        let mut own = Own {
            any: module.items.iter().any(has_overloads),
            fns: vec![],
            classes: vec![],
            imports: vec![],
        };
        for (at, item) in module.items.iter().enumerate() {
            match &item.kind {
                ast::ItemKind::Function(f) if !f.overloads.is_empty() => {
                    let name = f.sig.name.name.clone();
                    own.fns.push((name, f.overloads.len(), item.exported));
                }
                ast::ItemKind::Class(d) => {
                    let counts = d
                        .methods
                        .iter()
                        .filter(|m| !m.decl.overloads.is_empty())
                        .map(|m| (m.decl.sig.name.name.clone(), m.decl.overloads.len()))
                        .collect();
                    let base = d.extends.as_ref().and_then(type_name);
                    own.classes.push((d.name.name.clone(), (counts, base)));
                }
                ast::ItemKind::Import(_) => own.imports.push(at),
                _ => {}
            }
        }
        own
    }

    /// The imports of `m`, whose this is.
    fn imports<'a>(
        &'a self,
        m: &'a SourceModule,
    ) -> impl Iterator<Item = (&'a ast::Item, &'a ast::Import)> {
        self.imports.iter().filter_map(|&at| {
            let item = m.ast.items.get(at)?;
            match &item.kind {
                ast::ItemKind::Import(imp) => Some((item, imp)),
                _ => None,
            }
        })
    }
}

/// The name a class type is written with (`B` of `B<T>` or `ns.B`).
fn type_name(t: &ast::TypeExpr) -> Option<String> {
    match &t.kind {
        ast::TypeExprKind::Named { path, .. } => path.last().map(|i| i.name.clone()),
        _ => None,
    }
}

/// Does a base class along the chain from `base` have at least `k + 1` signatures of method
/// `name` (so that signature `k` overrides one)?
fn base_has_signature<'a>(
    classes: &'a Classes,
    mut base: Option<&'a str>,
    name: &str,
    k: usize,
) -> bool {
    for _ in 0..64 {
        let Some((counts, next)) = base.and_then(|b| classes.get(b)) else {
            return false;
        };
        if counts.get(name).is_some_and(|&n| n > k) {
            return true;
        }
        base = next.as_deref();
    }
    false
}

/// The signatures of `methods` as methods of their own, after the implementations. A
/// signature of an `override` method overrides the base class's signature of the same number
/// when there is one.
fn methods(
    methods: &mut Vec<ast::Method>,
    base: Option<String>,
    classes: &Classes,
    out: &mut Rewritten,
) {
    let mut added = vec![];
    for m in methods.iter_mut() {
        if m.decl.overloads.is_empty() {
            continue;
        }
        let name = m.decl.sig.name.name.clone();
        out.methods.insert(name.clone());
        for (k, sig) in std::mem::take(&mut m.decl.overloads)
            .into_iter()
            .enumerate()
        {
            out.sig_spans.insert(sig.span, sig.name.span);
            if crate::overload_erasure::erasure_fits(&sig, &m.decl.sig) {
                out.generic_sigs.insert(sig.name.span);
            }
            note_adapted(out, &sig, &m.decl.sig);
            let is_override =
                m.is_override && base_has_signature(classes, base.as_deref(), &name, k);
            added.push(ast::Method {
                decl: signature_fn(sig, k, &name, true, &m.decl.sig),
                is_static: m.is_static,
                is_private: m.is_private,
                is_protected: m.is_protected,
                is_getter: false,
                is_setter: false,
                is_override,
                is_abstract: false,
                is_property: false,
            });
        }
    }
    methods.extend(added);
}

/// Per module path, the overloaded functions it exports (with their signature counts),
/// following re-exports.
fn exported_sets(
    modules: &[SourceModule],
    own: &[std::sync::Arc<Own>],
) -> FxHashMap<String, FxHashMap<String, usize>> {
    let mut sets: FxHashMap<String, FxHashMap<String, usize>> = FxHashMap::default();
    // Every overloaded function of each module (an export list `export { f }` names local ones).
    let mut locals: FxHashMap<String, FxHashMap<String, usize>> = FxHashMap::default();
    for (m, own) in modules.iter().zip(own) {
        for (name, n, exported) in &own.fns {
            let of = |sets: &mut FxHashMap<String, FxHashMap<String, usize>>| {
                let set = sets.entry(m.path.clone()).or_default();
                set.insert(name.clone(), *n);
            };
            of(&mut locals);
            if *exported {
                of(&mut sets);
            }
        }
    }
    // Re-exports, until nothing changes (chains of them are short).
    loop {
        let mut changed = false;
        for (m, own) in modules.iter().zip(own) {
            for (_, imp) in own.imports(m).filter(|(item, _)| item.exported) {
                let source = match imp.from.is_empty() {
                    true => locals.get(&m.path).cloned(),
                    false => m
                        .imports
                        .iter()
                        .find(|(spec, _)| *spec == imp.from)
                        .and_then(|(_, path)| sets.get(path).cloned()),
                };
                let Some(source) = source else { continue };
                let mut found = vec![];
                if imp.all {
                    found.extend(source.iter().map(|(n, c)| (n.clone(), *c)));
                }
                for n in &imp.names {
                    if let Some(c) = source.get(&n.name.name) {
                        let alias = n.alias.as_ref().unwrap_or(&n.name);
                        found.push((alias.name.clone(), *c));
                    }
                }
                let set = sets.entry(m.path.clone()).or_default();
                for (n, c) in found {
                    if set.insert(n, c) != Some(c) {
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            return sets;
        }
    }
}

/// `{ f, g as h }` with `target`'s overloaded `f` also brings `f#0`, `f#1`, ...
fn add_sig_names(names: &mut Vec<ast::ImportName>, target: &FxHashMap<String, usize>) {
    let mut added = vec![];
    for n in names.iter() {
        let Some(&count) = target.get(&n.name.name) else {
            continue;
        };
        for k in 0..count {
            let rename = |i: &ast::Ident| ast::Ident {
                name: sig_name(&i.name, k),
                span: i.span,
            };
            added.push(ast::ImportName {
                name: rename(&n.name),
                alias: n.alias.as_ref().map(rename),
                type_only: n.type_only,
            });
        }
    }
    names.extend(added);
}

/// Signature `k` of `name` as a function (or a method, calling `this.name`) whose body calls
/// the implementation `imp` with its parameters.
///
/// - An optional parameter is passed only when it is not `null`, so the implementation's
///   default for it applies: `if (b == null) return f(a); return f(a, b);`.
/// - The signature is not `async` itself (it returns the implementation's promise), unless it
///   promises a narrower result than an `async` implementation (not `any`): then it awaits the
///   implementation's result and converts that (`return await f(a);`).
/// - The implementation's type parameters are passed explicitly when the signature has type
///   parameters of the same names.
pub(crate) fn signature_fn(
    mut sig: ast::FnSig,
    k: usize,
    name: &str,
    method: bool,
    imp: &ast::FnSig,
) -> ast::FnDecl {
    let span = sig.span;
    let expr = |kind| ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    };
    let ident = |n: &str| ast::Ident {
        name: n.to_string(),
        span,
    };
    let callee = match method {
        true => expr(ast::ExprKind::Member {
            object: Box::new(expr(ast::ExprKind::This)),
            prop: ident(name),
            optional: false,
        }),
        false => expr(ast::ExprKind::Ident(ident(name))),
    };
    let named_generics = !imp.generics.is_empty()
        && imp
            .generics
            .iter()
            .all(|g| sig.generics.iter().any(|s| s.name.name == g.name.name));
    let type_args: Vec<ast::TypeExpr> = match named_generics {
        true => imp
            .generics
            .iter()
            .map(|g| ast::TypeExpr {
                kind: ast::TypeExprKind::Named {
                    path: vec![ident(&g.name.name)],
                    args: vec![],
                },
                span,
            })
            .collect(),
        false => vec![],
    };
    let returns_void = match &sig.ret {
        None => true,
        Some(t) => is_named(t, "void") || matches!(t.kind, ast::TypeExprKind::Void),
    };
    // Awaiting the implementation: an `async` signature over an `async` implementation whose
    // promised results are written differently.
    let awaits = imp.is_async
        && match (promised(sig.ret.as_ref()), promised(imp.ret.as_ref())) {
            // The promise of an `any` is the call's own, converted (`signature_conversion`).
            (Some(a), Some(b)) => !same_type(a, b) && !is_named(b, "any"),
            _ => false,
        };
    sig.is_async = awaits;
    // `f(a, b, ...)` with the first `n` parameters.
    let call = |n: usize| {
        let args = sig.params[..n]
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let read = expr(ast::ExprKind::Ident(ident(&p.name.name)));
                let adapter = (imp.params.get(i))
                    .and_then(|ip| crate::overload_adapter::rest_adapter(p, ip, name, span));
                if let Some(arrow) = adapter {
                    return arrow;
                }
                let cast = (imp.params.get(i)).and_then(|ip| {
                    crate::overload_adapter::rest_param_cast(p, ip, &sig, imp, span)
                });
                if let Some(cast) = cast {
                    return cast;
                }
                match p.rest {
                    true => expr(ast::ExprKind::Spread(Box::new(read))),
                    false => read,
                }
            })
            .collect();
        let call = expr(ast::ExprKind::Call {
            callee: Box::new(callee.clone()),
            type_args: type_args.clone(),
            args,
            optional: false,
        });
        match awaits {
            true => expr(ast::ExprKind::Await(Box::new(call))),
            false => call,
        }
    };
    let stmt = |kind| ast::Stmt { kind, span };
    // The statements that end the body with the call of the first `n` parameters.
    let finish = |n: usize| match returns_void {
        true => vec![
            stmt(ast::StmtKind::Expr(call(n))),
            stmt(ast::StmtKind::Return(None)),
        ],
        false => vec![stmt(ast::StmtKind::Return(Some(call(n))))],
    };
    let mut stmts = vec![];
    if !sig.params.iter().any(|p| p.rest) {
        for (i, p) in sig.params.iter().enumerate().filter(|(_, p)| p.optional) {
            let is_null = expr(ast::ExprKind::Binary {
                op: ast::BinaryOp::Eq,
                lhs: Box::new(expr(ast::ExprKind::Ident(ident(&p.name.name)))),
                rhs: Box::new(expr(ast::ExprKind::Lit(ast::Lit::Null))),
            });
            stmts.push(stmt(ast::StmtKind::If {
                cond: is_null,
                then: ast::Block {
                    stmts: finish(i),
                    span,
                },
                els: None,
            }));
        }
    }
    let mut last = finish(sig.params.len());
    if returns_void {
        last.pop();
    }
    stmts.extend(last);
    sig.name.name = sig_name(name, k);
    ast::FnDecl {
        sig,
        body: ast::Block { stmts, span }.into(),
        overloads: vec![],
    }
}

/// Records the parameters of implementation `imp` that signature `sig` passes adapters for.
fn note_adapted(out: &mut Rewritten, sig: &ast::FnSig, imp: &ast::FnSig) {
    let name = &imp.name.name;
    for (i, (p, ip)) in sig.params.iter().zip(&imp.params).enumerate() {
        if crate::overload_adapter::rest_adapter(p, ip, name, sig.span).is_some() {
            out.adapted.insert(crate::overload_adapter::Adapted {
                imp: (imp.span, imp.name.span),
                name: name.clone(),
                param: i,
                param_name: ip.name.name.clone(),
            });
        }
    }
}

/// Is `t` the plain named type `name`?
fn is_named(t: &ast::TypeExpr, name: &str) -> bool {
    matches!(&t.kind, ast::TypeExprKind::Named { path, args }
        if args.is_empty() && path.len() == 1 && path[0].name == name)
}

/// `T` of a written `Promise<T>` result.
fn promised(t: Option<&ast::TypeExpr>) -> Option<&ast::TypeExpr> {
    match &t?.kind {
        ast::TypeExprKind::Named { path, args } if path.len() == 1 && path[0].name == "Promise" => {
            args.first()
        }
        _ => None,
    }
}

/// Are `a` and `b` written alike (spans aside)? `false` for the kinds of type it doesn't
/// compare, which only costs an `await`.
pub(crate) fn same_type(a: &ast::TypeExpr, b: &ast::TypeExpr) -> bool {
    use ast::TypeExprKind as T;
    let all = |x: &[ast::TypeExpr], y: &[ast::TypeExpr]| {
        x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same_type(x, y))
    };
    match (&a.kind, &b.kind) {
        (T::Named { path: p, args: x }, T::Named { path: q, args: y }) => {
            p.len() == q.len() && p.iter().zip(q).all(|(p, q)| p.name == q.name) && all(x, y)
        }
        (T::Array(x), T::Array(y)) => same_type(x, y),
        (T::Tuple { elems: x, .. }, T::Tuple { elems: y, .. }) | (T::Union(x), T::Union(y)) => {
            all(x, y)
        }
        (T::Null, T::Null) | (T::Void, T::Void) => true,
        _ => false,
    }
}

/// Errors reported in a signature's body: the signature doesn't fit the implementation
/// (TypeScript's TS2394), with what didn't fit as a note; one per signature, the first. A type
/// mismatch in a signature with type parameters (`generic`, by name span) also says why
/// TypeScript may accept it: it compares the two with their type parameters as `any`.
pub(crate) fn report_misfits(
    diags: &mut Vec<Diagnostic>,
    sig_spans: &FxHashMap<Span, Span>,
    generic: &FxHashSet<Span>,
) {
    let mut reported = FxHashSet::default();
    diags.retain(|d| {
        let at = d.labels.first().map(|l| l.span);
        !d.is_error() || at.is_none_or(|at| !sig_spans.contains_key(&at) || reported.insert(at))
    });
    for d in diags.iter_mut().filter(|d| d.is_error()) {
        let Some(label) = d.labels.first_mut() else {
            continue;
        };
        let Some(&name) = sig_spans.get(&label.span) else {
            continue;
        };
        label.span = name;
        let what = std::mem::replace(
            &mut d.message,
            "this overload signature is not compatible with its implementation signature"
                .to_string(),
        );
        let mismatch = what == "mismatched types"
            || what.contains("is not assignable")
            || what.contains("does not satisfy the constraint");
        d.notes.insert(0, what);
        if mismatch && generic.contains(&name) {
            d.notes.push(
                "TypeScript compares a signature with its implementation with their type parameters as `any`, so it may accept this; Velt passes the signature's arguments to the implementation, so each must convert to the implementation's parameter type"
                    .to_string(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_names_round_trip() {
        assert_eq!(sig_of(&sig_name("signal", 1)), Some("signal"));
        assert_eq!(sig_of("#x#0"), Some("#x"));
        assert_eq!(sig_of("#x"), None);
        assert_eq!(sig_of("f#"), None);
        assert_eq!(sig_of("f#a"), None);
        assert_eq!(sig_of("f"), None);
    }

    fn module(path: &str, src: &str, is_std: bool) -> SourceModule {
        let (ast, d) = velt_syntax::parse_file(velt_common::FileId(0), src);
        assert!(d.is_empty(), "{d:?}");
        SourceModule {
            path: path.into(),
            is_std,
            package: None,
            worker_class: Default::default(),
            extra: false,
            file: velt_common::FileId(0),
            ast: ast.into(),
            imports: Default::default(),
            jsx_runtime: None,
            lazy_bodies: Default::default(),
        }
    }

    /// Two std modules: `B`'s overloaded override of `A`'s overloaded `m`, and a class `Other`,
    /// then the program's `src`.
    fn modules(src: Option<&str>) -> Vec<SourceModule> {
        let a =
            "export class A extends Root {\n  m(x: number): number;\n  m(x: string): string;\n  \
                 m(x: number | string): number | string { return x; }\n}\nexport class Other {}\n";
        let b = "import { A } from \"./a\";\nexport class B extends A {\n  \
                 override m(x: number): number;\n  override m(x: string): string;\n  \
                 override m(x: number | string): number | string { return x; }\n}\n";
        let mut all = vec![module("std/a.velt", a, true), module("std/b.velt", b, true)];
        all.extend(src.map(|s| module("main", s, false)));
        all
    }

    /// std's modules as [`rewrite`] makes them beside the program's `src`.
    fn std_rewritten(src: Option<&str>) -> String {
        let out = rewrite(&modules(src)).expect("std has overloads");
        let std: Vec<&ast::Module> = (out.modules.iter().filter(|m| m.is_std))
            .map(|m| &*m.ast)
            .collect();
        format!("{std:?}")
    }

    /// `reaches_std` stops a program whose classes are named as one along the base chain of std's
    /// overloaded override (`A`, and `Root`, which std names but declares no class for), and
    /// lets through one named as another std class (`Other`), which leaves std's rewrite as it is.
    #[test]
    fn a_program_reaches_std_s_rewrite_by_the_names_it_looks_up() {
        let alone = std_rewritten(None);
        let programs = [
            ("class Other { m(): number { return 1; } }", false),
            ("class Z extends Other {}", false),
            ("class A { m(): number { return 1; } }", true),
            ("class Root {}", true),
            (
                "function f(x: number): number;\nfunction f(x: number): number { return x; }",
                false,
            ),
        ];
        for (src, reaches) in programs {
            assert_eq!(reaches_std(&modules(Some(src)), None), reaches, "{src}");
            // A program it lets through leaves std's rewrite as it is.
            if !reaches {
                assert_eq!(std_rewritten(Some(src)), alone, "{src}");
            }
        }
        // The names it stops at can change it: a program class `A` overwrites std's entry, so
        // std's override signatures become plain methods.
        assert_ne!(std_rewritten(Some(programs[2].0)), alone);
    }
}
