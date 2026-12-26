//! Type parameters of a class, an interface or a type alias that only name errors: the `E` of
//! `type Handler<E> = (n: number) => Promise<number, E>`, written where a std type took its errors
//! (`crate::error_arguments`), after `throws`, or as such a parameter of another type of the program.
//!
//! No type names errors any more, so `E` is `Error` wherever its declaration says it, which is where the
//! warning is. The type still takes the argument (`Handler<IoError>`), as an error or `never`, and is the
//! same type whichever it is. One that something else says too (`last: E`) is a type parameter like any
//! other, and refused where it names errors.
//!
//! Which are such parameters is read from the declarations as they are written, once, before any type is
//! resolved ([`Ctx::find_error_params`]). A function's own are `error_arguments::error_params`.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};
use velt_syntax::ast::{self, TypeExpr, TypeExprKind as K};
use velt_syntax::visit::{walk_fn, walk_interface, walk_type_decl, walk_type_expr, Visit};

use crate::collect::Added;
use crate::ctx::{Ctx, Item};
use crate::defs::DefInfo;
use crate::error_arguments::ErrorArgument;
use crate::hir::{DefId, TyId};
use crate::type_defaults::DefaultsOf;

/// The program's (module docs).
#[derive(Clone, Default)]
pub(crate) struct ErrorParams {
    /// Whose they are, by position.
    of: FxHashSet<(DefaultsOf, usize)>,
    /// Where their declarations say them.
    said: FxHashSet<Span>,
}

/// A declaration with type parameters.
#[derive(Clone, Copy)]
enum Decl<'m> {
    Type(&'m ast::TypeDecl),
    Iface(&'m ast::InterfaceDecl),
    Alias(&'m ast::TypeAlias),
}

/// How a declaration says one of its type parameters.
#[derive(Clone, Copy, PartialEq)]
enum Said {
    /// As the errors of a std type.
    Errors,
    /// After `throws`.
    Thrown,
    /// As this type parameter of another type.
    Passed(DefaultsOf, usize),
}

impl<'m> Decl<'m> {
    fn generics(self) -> &'m [ast::GenericParam] {
        match self {
            Decl::Type(d) => &d.generics,
            Decl::Iface(d) => &d.generics,
            Decl::Alias(d) => &d.generics,
        }
    }

    /// The signatures written in it.
    fn sigs(self) -> Vec<&'m ast::FnSig> {
        match self {
            Decl::Type(d) => (d.constructor.iter())
                .chain(d.methods.iter().map(|m| &m.decl))
                .map(|f| &f.sig)
                .collect(),
            Decl::Iface(d) => (d.methods.iter().map(|m| &m.sig))
                .chain(d.call_sigs.iter().map(|s| &s.sig))
                .collect(),
            Decl::Alias(_) => vec![],
        }
    }

    /// The types it is made of beside its signatures.
    fn types(self) -> Vec<&'m TypeExpr> {
        match self {
            Decl::Type(d) => (d.extends.iter())
                .chain(&d.implements)
                .chain(d.fields.iter().map(|f| &f.ty))
                .collect(),
            Decl::Iface(d) => (d.extends.iter())
                .chain(d.fields.iter().map(|f| &f.ty))
                .collect(),
            Decl::Alias(d) => vec![&d.ty],
        }
    }

    /// Everything in it, its methods' bodies too.
    fn walk(self, v: &mut dyn Visit<'m>) {
        match self {
            Decl::Type(d) => walk_type_decl(d, v),
            Decl::Iface(d) => walk_interface(d, v),
            Decl::Alias(d) => walk_type_expr(&d.ty, v),
        }
    }
}

/// Is `t` the type parameter `name` alone?
fn is_param(t: &TypeExpr, name: &str) -> bool {
    matches!(&t.kind, K::Named { path, args }
        if args.is_empty() && path.len() == 1 && path[0].name == name)
}

/// Where a declaration says `name`, one of its type parameters, and what hides it there: a function or a
/// function type with a type parameter of that name.
struct Mentions<'n> {
    name: &'n str,
    at: Vec<Span>,
    hidden: Vec<Span>,
}

impl<'n> Mentions<'n> {
    fn new(name: &'n str) -> Self {
        Mentions {
            name,
            at: vec![],
            hidden: vec![],
        }
    }

    fn own(&mut self, generics: &[ast::GenericParam], span: Span) {
        if generics.iter().any(|g| g.name.name == self.name) {
            self.hidden.push(span);
        }
    }

    fn found(self) -> impl Iterator<Item = Span> {
        let Mentions { at, hidden, .. } = self;
        at.into_iter()
            .filter(move |s| !hidden.iter().any(|h| h.lo <= s.lo && s.hi <= h.hi))
    }
}

impl<'a> Visit<'a> for Mentions<'_> {
    fn ty(&mut self, t: &'a TypeExpr) {
        if is_param(t, self.name) {
            self.at.push(t.span);
        }
        if let K::GenericFunction { type_params, .. } = &t.kind {
            self.own(type_params, t.span);
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        if let ast::ExprKind::Arrow { type_params, .. } = &e.kind {
            self.own(type_params, e.span);
        }
    }
}

/// The type of `t`'s name in a module, if the program declares it: whose type parameters its arguments
/// are for; `Err` for a type of std.
type Named<'f> = &'f dyn Fn(&str, Span) -> Option<Result<DefaultsOf, ()>>;

/// How the types visited say things, by place.
struct Says<'f> {
    named: Named<'f>,
    said: FxHashMap<Span, Said>,
}

impl Says<'_> {
    fn mark(&mut self, t: &TypeExpr, said: Said) {
        struct All<'s>(&'s mut FxHashMap<Span, Said>, Said);
        impl<'a> Visit<'a> for All<'_> {
            fn ty(&mut self, t: &'a TypeExpr) {
                self.0.insert(t.span, self.1);
            }
        }
        walk_type_expr(t, &mut All(&mut self.said, said));
    }
}

impl<'a> Visit<'a> for Says<'_> {
    fn ty(&mut self, t: &'a TypeExpr) {
        match &t.kind {
            K::Named { path, args } if path.len() == 1 && !args.is_empty() => {
                let name = path[0].name.as_str();
                match (self.named)(name, t.span) {
                    Some(Ok(of)) => {
                        for (i, a) in args.iter().enumerate() {
                            self.mark(a, Said::Passed(of, i));
                        }
                    }
                    _ => {
                        if let Some(e) = crate::error_arguments::named_errors(name, args) {
                            self.mark(e, Said::Errors);
                        }
                    }
                }
            }
            K::Function {
                throws: Some(e), ..
            } => self.mark(e, Said::Thrown),
            _ => {}
        }
    }
}

impl<'m> Ctx<'m> {
    /// Finds them among the declarations from `from` on (module docs).
    pub(crate) fn find_error_params(&mut self, from: Added) {
        if !crate::throws::common::common().types {
            return;
        }
        let mut decls: Vec<(DefaultsOf, usize, Decl<'m>)> = vec![];
        for (i, info) in self.info.iter().enumerate().skip(from.defs as usize) {
            let (module, decl) = match info {
                DefInfo::Adt(a) if !self.scopes[a.module].is_std && a.generics.len() > 0 => {
                    (a.module, a.decl.get().map(Decl::Type))
                }
                DefInfo::Iface(a) if !self.scopes[a.module].is_std && a.generics.len() > 0 => {
                    (a.module, a.decl.get().map(Decl::Iface))
                }
                _ => continue,
            };
            decls.extend(decl.map(|d| (DefaultsOf::Def(DefId(i as u32)), module, d)));
        }
        for (a, info) in self.aliases.iter().enumerate().skip(from.aliases) {
            if !info.decl.generics.is_empty() && !self.scopes[info.module].is_std {
                decls.push((
                    DefaultsOf::Alias(a as u32),
                    info.module,
                    Decl::Alias(info.decl),
                ));
            }
        }
        if decls.is_empty() {
            return;
        }
        // Per parameter, how it is said: none is for those that something else says too.
        let mut said: Vec<((DefaultsOf, usize), Vec<Said>)> = vec![];
        for &(of, module, decl) in &decls {
            for (i, how) in self.says(module, decl).into_iter().enumerate() {
                said.extend(how.map(|h| ((of, i), h)));
            }
        }
        // Those that only pass theirs on to one that isn't such a parameter aren't one.
        loop {
            let only: FxHashSet<_> = said.iter().map(|(p, _)| *p).collect();
            let before = said.len();
            said.retain(|(_, how)| {
                (how.iter()).all(|s| !matches!(s, Said::Passed(d, i) if !only.contains(&(*d, *i))))
            });
            if said.len() == before {
                break;
            }
        }
        // And one is said as errors somewhere on the way: a `throws E` alone means what it says.
        let mut of: FxHashSet<(DefaultsOf, usize)> = FxHashSet::default();
        loop {
            let before = of.len();
            for (p, how) in &said {
                let errors = how.iter().any(|s| match s {
                    Said::Errors => true,
                    Said::Passed(d, i) => of.contains(&(*d, *i)),
                    Said::Thrown => false,
                });
                if errors {
                    of.insert(*p);
                }
            }
            if of.len() == before {
                break;
            }
        }
        for &(d, _, decl) in &decls {
            for (i, g) in decl.generics().iter().enumerate() {
                if of.contains(&(d, i)) {
                    let mut m = Mentions::new(&g.name.name);
                    decl.walk(&mut m);
                    // A method's own type parameter is in its signature and its body.
                    if let Decl::Type(t) = decl {
                        for f in t.methods.iter().map(|m| &m.decl) {
                            if f.sig.generics.iter().any(|o| o.name.name == g.name.name) {
                                let mut own = Mentions::new(&g.name.name);
                                walk_fn(f, &mut own);
                                m.hidden.extend(own.at);
                            }
                        }
                    }
                    if let Decl::Iface(_) = decl {
                        let hides = |s: &&ast::FnSig| {
                            (s.generics.iter()).any(|o| o.name.name == g.name.name)
                        };
                        for s in decl.sigs().into_iter().filter(hides) {
                            m.hidden.extend(sig_mentions(s, &g.name.name));
                        }
                    }
                    self.deferred_arguments.error_params.said.extend(m.found());
                }
            }
        }
        self.deferred_arguments.error_params.of.extend(of);
    }

    /// How `decl` of `module` says each of its type parameters; `None` for one it says as anything but
    /// errors, or not at all.
    fn says(&self, module: usize, decl: Decl) -> Vec<Option<Vec<Said>>> {
        let named = |name: &str, at: Span| {
            let of = match self.lookup_type_item_at(module, name, at)? {
                Item::Alias(a) => (DefaultsOf::Alias(a), self.aliases[a as usize].module),
                Item::Def(d) => match &self.info[d.0 as usize] {
                    DefInfo::Adt(a) => (DefaultsOf::Def(d), a.module),
                    DefInfo::Iface(i) => (DefaultsOf::Def(d), i.module),
                    _ => return None,
                },
            };
            Some(match self.scopes[of.1].is_std {
                true => Err(()),
                false => Ok(of.0),
            })
        };
        let mut says = Says {
            named: &named,
            said: FxHashMap::default(),
        };
        let types = decl.types();
        for t in &types {
            walk_type_expr(t, &mut says);
        }
        let sigs = decl.sigs();
        for s in &sigs {
            if let Some(e) = &s.throws {
                says.mark(e, Said::Thrown);
            }
            for t in sig_types(s) {
                walk_type_expr(t, &mut says);
            }
        }
        let bounds = decl.generics().iter().flat_map(|g| &g.bounds);
        let bounds: Vec<_> = bounds.collect();
        (decl.generics().iter())
            .map(|g| {
                let name = &g.name.name;
                let mut m = Mentions::new(name);
                (types.iter().chain(&bounds)).for_each(|t| walk_type_expr(t, &mut m));
                let mut at: Vec<Span> = m.found().collect();
                for s in &sigs {
                    if !s.generics.iter().any(|o| o.name.name == *name) {
                        at.extend(sig_mentions(s, name));
                    }
                }
                let how: Option<Vec<Said>> = at.iter().map(|s| says.said.get(s).copied()).collect();
                how.filter(|h| !h.is_empty())
            })
            .collect()
    }

    /// Is the type parameter said at `at` one?
    pub(crate) fn said_as_error(&self, at: Span) -> bool {
        !self.deferred_arguments.error_params.said.is_empty()
            && self.deferred_arguments.error_params.said.contains(&at)
    }

    /// Is type parameter `i` of `of` one?
    pub(crate) fn is_error_param(&self, of: DefaultsOf, i: usize) -> bool {
        self.deferred_arguments.error_params.of.contains(&(of, i))
    }

    /// The type that stands for whichever error argument `i` of `of` is: the class it must extend, or
    /// `Error`.
    fn error_param_type(&mut self, of: DefaultsOf, i: usize) -> Option<TyId> {
        let (module, generics) = match of {
            DefaultsOf::Alias(a) => {
                let a = &self.aliases[a as usize];
                (a.module, &a.decl.generics)
            }
            DefaultsOf::Def(d) => match &self.info[d.0 as usize] {
                DefInfo::Adt(a) => (a.module, &a.decl.get()?.generics),
                DefInfo::Iface(a) => (a.module, &a.decl.get()?.generics),
                _ => return None,
            },
        };
        match generics.get(i)?.bounds.first() {
            Some(b) => Some(self.resolve_type(b, &crate::resolve::TyEnv::new(module, &[]))),
            None => self.common_error(),
        }
    }

    /// The type arguments `args` that `t` gives `of`, called `name`: those for such a parameter are
    /// checked, and are the one type that stands for them all.
    pub(crate) fn error_param_args(
        &mut self,
        of: DefaultsOf,
        name: &str,
        args: &mut [TyId],
        t: &TypeExpr,
    ) {
        if self.deferred_arguments.error_params.of.is_empty() {
            return;
        }
        for (i, arg) in args.iter_mut().enumerate() {
            if !self.is_error_param(of, i) {
                continue;
            }
            let given = match &t.kind {
                K::Named { args, .. } => args.get(i),
                _ => None,
            };
            self.only_an_error(name, *arg, (given, t.span));
            if let Some(e) = self.error_param_type(of, i) {
                *arg = e;
            }
        }
    }

    /// `arg`, written as `given` for such a parameter of `name` (at `whole`), is an error, or is refused.
    fn only_an_error(&mut self, name: &str, arg: TyId, (given, whole): (Option<&TypeExpr>, Span)) {
        let at = given.map_or(whole, |g| g.span);
        let shown = given.and_then(crate::error_arguments::written);
        let shown = shown.unwrap_or_else(|| self.display(arg));
        let refused = Diagnostic::error(
            format!("`{shown}` is no error, and this type argument of `{name}` names what is thrown"),
            at,
        )
        .with_note("only an `Error` can be thrown: write a class that extends `Error`, or leave the type parameter out of the declaration");
        self.error_argument(ErrorArgument {
            ty: arg,
            span: at,
            note: None,
            refused,
        });
    }

    /// What a `new` of class `of` gives its type parameters, `written` in type arguments or not: as
    /// [`Self::error_param_args`].
    pub(crate) fn error_param_slots(
        &mut self,
        of: DefId,
        slots: &mut [Option<TyId>],
        written: Option<&[TypeExpr]>,
        class: Span,
    ) {
        if self.deferred_arguments.error_params.of.is_empty() {
            return;
        }
        for (i, slot) in slots.iter_mut().enumerate() {
            if !self.is_error_param(DefaultsOf::Def(of), i) {
                continue;
            }
            if let Some(arg) = *slot {
                let name = self.adt(of).map(|a| a.name.clone()).unwrap_or_default();
                let given = written.and_then(|w| w.get(i));
                self.only_an_error(&name, arg, (given, class));
                *slot = self.error_param_type(DefaultsOf::Def(of), i);
            }
        }
    }

    /// The defaults of `of`'s `n` type parameters (none, or one each), with that type for such a one.
    pub(crate) fn error_param_defaults(
        &mut self,
        of: DefId,
        n: usize,
        defaults: &mut Vec<Option<TyId>>,
    ) {
        for i in (0..n)
            .filter(|_| !self.deferred_arguments.error_params.of.is_empty())
            .collect::<Vec<_>>()
        {
            if self.is_error_param(DefaultsOf::Def(of), i) {
                defaults.resize(n, None);
                defaults[i] = self.error_param_type(DefaultsOf::Def(of), i);
            }
        }
    }

    /// `args` of the type `of`, some of them still open (`Param`): what stands for such a parameter.
    pub(crate) fn fixed_error_params(&mut self, of: DefId, args: &mut [TyId]) {
        for (i, arg) in args.iter_mut().enumerate() {
            if self.is_error_param(DefaultsOf::Def(of), i) {
                if let Some(e) = self.error_param_type(DefaultsOf::Def(of), i) {
                    *arg = e;
                }
            }
        }
    }
}

/// The types of a signature.
fn sig_types(s: &ast::FnSig) -> impl Iterator<Item = &TypeExpr> {
    (s.generics.iter().flat_map(|g| &g.bounds))
        .chain(s.params.iter().map(|p| &p.ty))
        .chain(&s.ret)
        .chain(s.this_param.as_deref())
        .chain(&s.throws)
}

/// Where the types of `s` say `name`.
fn sig_mentions(s: &ast::FnSig, name: &str) -> Vec<Span> {
    let mut m = Mentions::new(name);
    for t in sig_types(s) {
        walk_type_expr(t, &mut m);
    }
    m.found().collect()
}
