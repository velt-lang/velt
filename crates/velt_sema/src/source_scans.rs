//! Scans of a module's syntax for what decides whether the program needs some runtime support.

/// Does `module` call `Object.create(null)`? Then records may have no prototype, which `in`,
/// printing and cloning test at run time (`hir::Program::null_proto_records`); other programs
/// get none of that code.
pub(crate) fn calls_object_create_null(module: &velt_syntax::ast::Module) -> bool {
    use velt_syntax::ast::{self, ExprKind as E};
    struct Find(bool);
    impl<'a> velt_syntax::visit::Visit<'a> for Find {
        fn expr(&mut self, e: &'a ast::Expr) {
            let E::Call { callee, args, .. } = &e.kind else {
                return;
            };
            let (E::Member { object, prop, .. }, [arg]) = (&callee.kind, args.as_slice()) else {
                return;
            };
            // As `object_create` accepts it: `null` in any parentheses.
            let mut arg = arg;
            while let E::Paren(inner) = &arg.kind {
                arg = inner;
            }
            if prop.name == "create"
                && matches!(&object.kind, E::Ident(o) if crate::global_this::global_spelling(&o.name) == "Object")
                && matches!(arg.kind, E::Lit(ast::Lit::Null))
            {
                self.0 = true;
            }
        }
    }
    let mut f = Find(false);
    velt_syntax::visit::walk_module(module, &mut f);
    f.0
}

/// Does `module` read a `constructor` property (`x.constructor`)? Only then does the prelude's
/// `anyConstructor` hold the dispatch over the program's classes, whose objects are module
/// state (`body::expr::ctor_objects`); other programs get none of it.
pub(crate) fn reads_constructor(module: &velt_syntax::ast::Module) -> bool {
    use velt_syntax::ast::{self, ExprKind as E};
    struct Find(bool);
    impl<'a> velt_syntax::visit::Visit<'a> for Find {
        fn expr(&mut self, e: &'a ast::Expr) {
            if matches!(&e.kind, E::Member { prop, .. } if prop.name == "constructor") {
                self.0 = true;
            }
            // `new x.constructor(…)`, whose `x.constructor` is written as a type's path.
            if let E::New { class, .. } = &e.kind {
                if matches!(&class.kind, ast::TypeExprKind::Named { path, .. }
                    if path.len() > 1 && path.last().is_some_and(|p| p.name == "constructor"))
                {
                    self.0 = true;
                }
            }
        }
    }
    let mut f = Find(false);
    velt_syntax::visit::walk_module(module, &mut f);
    f.0
}

/// Does `module` write a union with `null` and a member that names a type parameter beside
/// another one, or inside (`R | Promise<R> | null`, `M<R> | null`)? At `R = void` the union
/// without the `null` would be a `T | undefined`, and a value can't hold `null` and `undefined`
/// apart in generic code yet (#930): such a program keeps its unions' `void` members as they are
/// (`hir::Program::void_members_kept`). The type parameters are told by name, wherever the module
/// declares them.
pub(crate) fn nullable_generic_unions(module: &velt_syntax::ast::Module) -> bool {
    use velt_syntax::ast::{self, ExprKind as E, ItemKind as I, TypeExprKind as K};
    use velt_syntax::visit::{walk_module, Visit};
    #[derive(Default)]
    struct Unions<'a> {
        params: rustc_hash::FxHashSet<&'a str>,
        nullable: Vec<&'a [ast::TypeExpr]>,
    }
    impl<'a> Unions<'a> {
        fn declare(&mut self, generics: &'a [ast::GenericParam]) {
            self.params
                .extend(generics.iter().map(|g| g.name.name.as_str()));
        }
    }
    impl<'a> Visit<'a> for Unions<'a> {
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
            if let E::Arrow { type_params, .. } = &e.kind {
                self.declare(type_params);
            }
        }
        fn ty(&mut self, t: &'a ast::TypeExpr) {
            match &t.kind {
                K::GenericFunction { type_params, .. } => self.declare(type_params),
                K::Union(ms) if ms.iter().any(|m| matches!(m.kind, K::Null)) => {
                    self.nullable.push(ms)
                }
                _ => {}
            }
        }
    }
    let mut u = Unions::default();
    walk_module(module, &mut u);
    let named = |t: &ast::TypeExpr| {
        matches!(&t.kind, K::Named { path, args }
        if path.len() == 1 && args.is_empty() && u.params.contains(path[0].name.as_str()))
    };
    let applied =
        |t: &ast::TypeExpr| matches!(&t.kind, K::Named { args, .. } if args.iter().any(named));
    u.nullable.iter().any(|ms| {
        let values = (ms.iter())
            .filter(|m| !matches!(m.kind, K::Null | K::Undefined | K::Void))
            .count();
        ms.iter().any(applied) || values > 1 && ms.iter().any(named)
    })
}

/// The string keys `module` tests with `in` (`"stamp" in f`), each with whether the module writes
/// a member of that name (`x.stamp = …`): a function converted to a type without its properties
/// keeps the tested ones (`body::expr::fn_keys`).
pub(crate) fn in_keys(module: &velt_syntax::ast::Module) -> Vec<(String, bool)> {
    use velt_syntax::ast::{self, BinaryOp, ExprKind as E, Lit};
    #[derive(Default)]
    struct Keys<'a> {
        tested: std::collections::BTreeSet<&'a str>,
        written: rustc_hash::FxHashSet<&'a str>,
    }
    impl<'a> velt_syntax::visit::Visit<'a> for Keys<'a> {
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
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
                        self.tested.insert(s);
                    }
                }
                E::Assign { target, .. } => match &target.kind {
                    E::Member { prop, .. } => {
                        self.written.insert(&prop.name);
                    }
                    E::Index { index, .. } => {
                        if let E::Lit(Lit::Str(s)) = &index.kind {
                            self.written.insert(s);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
    let mut k = Keys::default();
    velt_syntax::visit::walk_module(module, &mut k);
    (k.tested.iter())
        .map(|t| (t.to_string(), k.written.contains(t)))
        .collect()
}

/// What [`program`] found in the program's own modules (std is left out).
pub(crate) struct Found {
    /// Some module calls `Object.create(null)` ([`calls_object_create_null`]).
    pub null_proto: bool,
    /// Some module reads a `constructor` ([`reads_constructor`]).
    pub ctor_reads: bool,
    /// Some module defines accessors, or data properties that are not enumerable
    /// (`crate::defined_accessors::defines_accessors`).
    pub record_accessors: bool,
    /// Some module calls a `throw()` method (`crate::ts_protocol::calls_throw`).
    pub gen_throw: bool,
    /// Some module writes `R | Promise<R> | null` ([`nullable_generic_unions`]).
    pub void_members_kept: bool,
    /// The keys the modules test with `in`, and whether one writes such a member ([`in_keys`]).
    pub in_keys: std::collections::BTreeMap<String, bool>,
}

/// Scan the program's own modules once for every round of the check, each module on its own
/// (`crate::par`).
pub(crate) fn program(modules: &[crate::SourceModule]) -> Found {
    // Std is not scanned: neither weighed nor mapped, so a small program starts no threads.
    let own: Vec<&crate::SourceModule> = modules.iter().filter(|m| !m.is_std).collect();
    let weight = crate::par::module_weight(own.iter().copied());
    let scans = crate::par::map(&own, weight, |m| {
        let flags = [
            calls_object_create_null(&m.ast),
            reads_constructor(&m.ast),
            crate::defined_accessors::defines_accessors(&m.ast),
            crate::ts_protocol::calls_throw(std::slice::from_ref(*m)),
            nullable_generic_unions(&m.ast),
        ];
        (flags, in_keys(&m.ast))
    });
    let any = |k: usize| scans.iter().any(|(s, _)| s[k]);
    let mut keys = std::collections::BTreeMap::new();
    for (k, written) in scans.iter().flat_map(|(_, keys)| keys) {
        *keys.entry(k.clone()).or_insert(false) |= written;
    }
    // Known once every module is: a key one module tests, another may write.
    Found {
        null_proto: any(0),
        ctor_reads: any(1),
        record_accessors: any(2),
        gen_throw: any(3),
        void_members_kept: any(4),
        in_keys: keys,
    }
}
