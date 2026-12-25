//! The one scan of a module's syntax for what decides whether the program needs some runtime
//! support.

use rustc_hash::FxHashSet;
use velt_syntax::ast::{self, BinaryOp, ExprKind as E, ItemKind as I, Lit, TypeExprKind as K};
use velt_syntax::visit::{walk_module, Visit};

/// What one module has, found in one walk over it: each field says for what.
#[derive(Default)]
struct Scan<'a> {
    /// It calls `Object.create(null)` ([`creates_null`]).
    null_proto: bool,
    /// It reads a `constructor` property ([`reads_constructor`]).
    ctor_reads: bool,
    /// It defines an accessor, or a data property that is not enumerable
    /// (`crate::defined_accessors::defines_accessor`).
    accessors: bool,
    /// It calls a method named `throw` (`crate::ts_protocol::is_throw_call`).
    throws: bool,
    /// The names of the type parameters it declares anywhere, and its unions with `null`
    /// ([`Self::nullable_generic_unions`]).
    params: FxHashSet<&'a str>,
    nullable: Vec<&'a [ast::TypeExpr]>,
    /// The string keys it tests with `in` (`"stamp" in f`): a function converted to a type without
    /// its properties keeps the tested ones (`body::expr::fn_keys`).
    in_keys: std::collections::BTreeSet<&'a str>,
}

/// Is `e` a call of `Object.create(null)`? Then records may have no prototype, which `in`,
/// printing and cloning test at run time (`hir::Program::null_proto_records`); other programs
/// get none of that code.
fn creates_null(callee: &ast::Expr, args: &[ast::Expr]) -> bool {
    let (E::Member { object, prop, .. }, [arg]) = (&callee.kind, args) else {
        return false;
    };
    // As `object_create` accepts it: `null` in any parentheses.
    let mut arg = arg;
    while let E::Paren(inner) = &arg.kind {
        arg = inner;
    }
    prop.name == "create"
        && matches!(&object.kind, E::Ident(o) if crate::global_this::global_spelling(&o.name) == "Object")
        && matches!(arg.kind, E::Lit(Lit::Null))
}

/// Does `e` read a `constructor` property (`x.constructor`)? Only then does the prelude's
/// `anyConstructor` hold the dispatch over the program's classes, whose objects are module
/// state (`body::expr::ctor_objects`); other programs get none of it.
fn reads_constructor(e: &ast::Expr) -> bool {
    match &e.kind {
        E::Member { prop, .. } => prop.name == "constructor",
        // `new x.constructor(…)`, whose `x.constructor` is written as a type's path.
        E::New { class, .. } => {
            matches!(&class.kind, K::Named { path, .. }
                if path.len() > 1 && path.last().is_some_and(|p| p.name == "constructor"))
        }
        _ => false,
    }
}

impl<'a> Scan<'a> {
    fn declare(&mut self, generics: &'a [ast::GenericParam]) {
        self.params
            .extend(generics.iter().map(|g| g.name.name.as_str()));
    }

    /// Does the module write a union with `null` and a member that names a type parameter beside
    /// another one, or inside (`R | Promise<R> | null`, `M<R> | null`)? At `R = void` the union
    /// without the `null` would be a `T | undefined`, and a value can't hold `null` and
    /// `undefined` apart in generic code yet (#930): such a program keeps its unions' `void`
    /// members as they are (`hir::Program::void_members_kept`). The type parameters are told by
    /// name, wherever the module declares them.
    fn nullable_generic_unions(&self) -> bool {
        let named = |t: &ast::TypeExpr| {
            matches!(&t.kind, K::Named { path, args }
            if path.len() == 1 && args.is_empty() && self.params.contains(path[0].name.as_str()))
        };
        let applied =
            |t: &ast::TypeExpr| matches!(&t.kind, K::Named { args, .. } if args.iter().any(named));
        self.nullable.iter().any(|ms| {
            let values = (ms.iter())
                .filter(|m| !matches!(m.kind, K::Null | K::Undefined | K::Void))
                .count();
            ms.iter().any(applied) || values > 1 && ms.iter().any(named)
        })
    }
}

impl<'a> Visit<'a> for Scan<'a> {
    fn item(&mut self, i: &'a ast::Item) {
        match &i.kind {
            I::Class(t) | I::Struct(t) => {
                self.declare(&t.generics);
                t.methods
                    .iter()
                    .for_each(|m| self.declare(&m.decl.sig.generics));
            }
            I::Interface(t) => {
                self.declare(&t.generics);
                t.methods.iter().for_each(|m| self.declare(&m.sig.generics));
            }
            I::TypeAlias(t) => self.declare(&t.generics),
            _ => {}
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, _: &'a ast::Block) {
        self.declare(&sig.generics);
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Arrow { type_params, .. } => self.declare(type_params),
            E::Member { .. } | E::New { .. } => self.ctor_reads |= reads_constructor(e),
            E::Call { callee, args, .. } => {
                self.null_proto |= creates_null(callee, args);
                self.accessors |= crate::defined_accessors::defines_accessor(e);
                self.throws |= crate::ts_protocol::is_throw_call(e);
            }
            E::Binary {
                op: BinaryOp::In,
                lhs,
                ..
            } => {
                let mut k = lhs;
                while let E::Paren(inner) = &k.kind {
                    k = inner;
                }
                if let E::Lit(Lit::Str(s)) = &k.kind {
                    self.in_keys.insert(s);
                }
            }
            _ => {}
        }
    }

    fn ty(&mut self, t: &'a ast::TypeExpr) {
        match &t.kind {
            K::GenericFunction { type_params, .. } => self.declare(type_params),
            K::Union(ms) if ms.iter().any(|m| matches!(m.kind, K::Null)) => self.nullable.push(ms),
            _ => {}
        }
    }
}

/// What [`program`] found in the program's own modules (std is left out).
pub(crate) struct Found {
    /// Some module calls `Object.create(null)` ([`creates_null`]).
    pub null_proto: bool,
    /// Some module reads a `constructor` ([`reads_constructor`]).
    pub ctor_reads: bool,
    /// Some module defines accessors, or data properties that are not enumerable
    /// (`crate::defined_accessors::defines_accessor`).
    pub record_accessors: bool,
    /// Some module calls a `throw()` method (`crate::ts_protocol::is_throw_call`).
    pub gen_throw: bool,
    /// Some module writes `R | Promise<R> | null` ([`Scan::nullable_generic_unions`]).
    pub void_members_kept: bool,
    /// The keys the modules test with `in` ([`Scan`]).
    pub in_keys: std::collections::BTreeSet<String>,
}

/// Scan the program's own modules once for every round of the check, each module on its own
/// (`crate::par`).
pub(crate) fn program(modules: &[crate::SourceModule]) -> Found {
    // Std is not scanned: neither weighed nor mapped, so a small program starts no threads.
    let own: Vec<&crate::SourceModule> = modules.iter().filter(|m| !m.is_std).collect();
    let weight = crate::par::module_weight(own.iter().copied());
    let scans = crate::par::map(&own, weight, |m| {
        let mut scan = Scan::default();
        walk_module(&m.ast, &mut scan);
        let flags = [
            scan.null_proto,
            scan.ctor_reads,
            scan.accessors,
            scan.throws,
            scan.nullable_generic_unions(),
        ];
        (flags, scan.in_keys)
    });
    let any = |k: usize| scans.iter().any(|(s, _)| s[k]);
    let keys = scans
        .iter()
        .flat_map(|(_, keys)| keys)
        .map(|k| k.to_string())
        .collect();
    Found {
        null_proto: any(0),
        ctor_reads: any(1),
        record_accessors: any(2),
        gen_throw: any(3),
        void_members_kept: any(4),
        in_keys: keys,
    }
}
