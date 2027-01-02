//! The one scan of a module's syntax for what decides whether the program needs some runtime
//! support.

#[path = "nullable_unions.rs"]
mod nullable_unions;

use velt_syntax::ast::{self, BinaryOp, ExprKind as E, Lit, TypeExprKind as K};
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
    /// Its unions with `null`, and the types it declares ([`nullable_unions`]).
    unions: nullable_unions::Unions<'a>,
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

/// Does `e` read a `constructor` property (`x.constructor`, `x["constructor"]`)? Only then does the
/// prelude's
/// `anyConstructor` hold the dispatch over the program's classes, whose objects are module
/// state (`body::expr::ctor_objects`); other programs get none of it.
fn reads_constructor(e: &ast::Expr) -> bool {
    match &e.kind {
        E::Member { prop, .. } => prop.name == "constructor",
        E::Index { index, .. } => {
            matches!(&index.kind, E::Lit(Lit::Str(k)) if k.as_str() == "constructor")
        }
        // `new x.constructor(…)`, whose `x.constructor` is written as a type's path.
        E::New { class, .. } => {
            matches!(&class.kind, K::Named { path, .. }
                if path.len() > 1 && path.last().is_some_and(|p| p.name == "constructor"))
        }
        _ => false,
    }
}

impl<'a> Visit<'a> for Scan<'a> {
    fn item(&mut self, i: &'a ast::Item) {
        self.unions.item(i);
    }

    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        self.unions.function(sig, body);
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        self.unions.expr(e);
        match &e.kind {
            E::Member { .. } | E::Index { .. } | E::New { .. } => {
                self.ctor_reads |= reads_constructor(e)
            }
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
        self.unions.ty(t);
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
    /// Some module writes `R | Promise<R> | null` ([`nullable_unions`]).
    pub void_members_kept: bool,
    /// The keys the modules test with `in` ([`Scan`]).
    pub in_keys: std::collections::BTreeSet<String>,
}

/// Does `m` hold something the scan of a program's modules tells the whole check ([`Found`])? A
/// generated module that does is checked as a module of the program, which is scanned
/// (`crate::generated::needs_rewrite`): added to a check under way, the check would not know.
pub(crate) fn tells_the_check(m: &ast::Module) -> bool {
    let mut scan = Scan::default();
    walk_module(m, &mut scan);
    scan.null_proto
        || scan.ctor_reads
        || scan.accessors
        || scan.throws
        || !scan.in_keys.is_empty()
        || nullable_unions::keep_void(std::iter::once(&scan.unions.found()))
}

/// Scan the program's own modules once for every round of the check, each module on its own
/// (`crate::par`).
pub(crate) fn program(modules: &[crate::SourceModule]) -> Found {
    // Std is not scanned: neither weighed nor mapped, so a small program starts no threads.
    let own: Vec<_> = (modules.iter().enumerate())
        .filter(|(_, m)| !m.is_std)
        .map(|(i, m)| (i, m, ()))
        .collect();
    let scans = crate::kept_scans::map("source_scans", &own, |(_, m, ())| {
        let mut scan = Scan::default();
        walk_module(&m.ast, &mut scan);
        let flags = [
            scan.null_proto,
            scan.ctor_reads,
            scan.accessors,
            scan.throws,
        ];
        let keys: Vec<String> = scan.in_keys.iter().map(|k| k.to_string()).collect();
        (flags, keys, scan.unions.found())
    });
    let any = |k: usize| scans.iter().any(|s| s.0[k]);
    let keys = scans.iter().flat_map(|s| s.1.iter().cloned()).collect();
    Found {
        null_proto: any(0),
        ctor_reads: any(1),
        record_accessors: any(2),
        gen_throw: any(3),
        void_members_kept: nullable_unions::keep_void(scans.iter().map(|s| &s.2)),
        in_keys: keys,
    }
}
