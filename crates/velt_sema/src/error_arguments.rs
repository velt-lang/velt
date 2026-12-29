//! A std type whose last type argument named the errors (`Promise<T, E>`), where one is still written: no
//! type names them any more. What is written there is left out with a warning, so that a package can be
//! written for the version that has it and for this one; the next version refuses it. One that is no
//! error (a class extending `Error`, a union of them, `never`), as `string` or `unknown`, is told that
//! what is thrown is an `Error` from now on ([`THROWN`]): a `throw`, a `reject` or a `catch` of another
//! value is refused where it is.
//!
//! Each place gives a warning of its own ([`WARNED`]) and [`merge`] leaves one a file, with how many
//! places it has: a check may be made again, or kept, in parts. Of a package that was fetched, whose
//! files are not the user's to mend, the driver leaves one line ([`one_a_package`]).
//!
//! A type parameter there that nothing else says ([`error_only`]: the `E` of
//! `transaction<T, E>(f: () => Promise<T, E>): Promise<T> throws DbError | E`) is `Error`. One of a
//! class, an interface or an alias: `crate::error_params`.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, FileId, Severity, Span};
use velt_syntax::ast::{self, TypeExpr, TypeExprKind as K};
use velt_syntax::visit::{walk_type_expr, Visit};

use crate::ctx::{Ctx, Item};
use crate::defs::{DefInfo, ParamSig};
use crate::hir::{TyId, TyKind};
use crate::resolve::TyEnv;
use crate::type_defaults::DefaultsOf;

/// The message of each place, before [`merge`] says how many there are.
const WARNED: &str =
    "no type names its errors any more: the type of the errors written as a type argument here is left out";

/// What a type argument that is no error is told beside it.
const THROWN: &str = "what is thrown is an `Error` from now on, also where this said another type: look at what `throw` and `reject` are given and at the type a `catch` gives its value";

/// The type argument that named the errors, checked once base classes are known.
#[derive(Clone)]
pub(crate) struct ErrorArgument {
    pub ty: TyId,
    pub span: Span,
    /// What to write.
    pub note: String,
}

/// How many type arguments std's type `name` takes now, where it took one more, the errors.
fn takes(name: &str) -> Option<usize> {
    Some(match name {
        "Promise"
        | "PromiseLike"
        | "PromiseSettledResult"
        | "PromiseWithResolvers"
        | "Promise.withResolvers"
        | "IteratorHelper" => 1,
        "TaskScope" => 0,
        _ => return None,
    })
}

/// Of the type arguments `args` of std's type `name`, the one that names its errors, which it takes no
/// more.
pub(crate) fn named_errors<'a>(name: &str, args: &'a [TypeExpr]) -> Option<&'a TypeExpr> {
    match (takes(name), crate::ts_protocol::is_protocol(name)) {
        (Some(n), _) if args.len() == n + 1 => args.last(),
        (None, true) => args.get(1),
        _ => None,
    }
}

/// The note for std's type `name` written with `args`, one more than it takes: the exact type to
/// write there. `None` for any other type.
pub(crate) fn note(name: &str, args: &[TypeExpr]) -> Option<String> {
    let (last, kept) = args.split_last()?;
    if takes(name)? != kept.len() {
        return None;
    }
    let left = match kept.first() {
        Some(t) => format!("{name}<{}>", written(t).unwrap_or_else(|| "T".into())),
        None => name.to_string(),
    };
    // The errors of an async function, which its clause may still name.
    let clause = written(last)
        .filter(|e| name == "Promise" && !matches!(&**e, "Error" | "any" | "unknown" | "never"));
    let or = clause.map_or(String::new(), |e| format!(" (`{left} throws {e}`{CLAUSE})"));
    Some(format!(
        "write `{left}`{or}: every error is an `Error`, and a `catch` tests its class (`if (e instanceof MyError)`)"
    ))
}

/// How the note tells of a clause.
const CLAUSE: &str = " as the result of an async function";

/// `note` for a type that is no error, which no clause may name either.
fn without_clause(note: String) -> String {
    let end = note.find(CLAUSE).map(|i| i + CLAUSE.len() + 1);
    match end.and_then(|e| Some((note[..e].rfind(" (`")?, e))) {
        Some((start, end)) => format!("{}{}", &note[..start], &note[end..]),
        None => note,
    }
}

/// `t` as it is written, for the kinds of type a promise nearly always gives.
pub(crate) fn written(t: &TypeExpr) -> Option<String> {
    let all = |ts: &[TypeExpr]| ts.iter().map(written).collect::<Option<Vec<_>>>();
    Some(match &t.kind {
        K::Named { path, args } => {
            let path: Vec<&str> = path.iter().map(|p| p.name.as_str()).collect();
            match args.is_empty() {
                true => path.join("."),
                false => format!("{}<{}>", path.join("."), all(args)?.join(", ")),
            }
        }
        K::Array(e) if matches!(e.kind, K::Union(_)) => format!("({})[]", written(e)?),
        K::Array(e) => format!("{}[]", written(e)?),
        K::Tuple { elems, .. } => format!("[{}]", all(elems)?.join(", ")),
        K::Union(ts) => all(ts)?.join(" | "),
        K::Null => "null".into(),
        K::Undefined => "undefined".into(),
        K::Void => "void".into(),
        _ => return None,
    })
}

impl Ctx<'_> {
    /// `a` is written where a type took its errors: a warning, once base classes are known.
    pub(crate) fn error_argument(&mut self, a: ErrorArgument) {
        if !self.shapes_done {
            self.deferred_arguments.errors.push(a);
        } else if a.ty != self.ty.error {
            let error = self.names_only_errors(a.ty);
            let note = match error {
                true => a.note,
                false => without_clause(a.note),
            };
            let mut d = warned(a.span, note);
            if !error {
                d = d.with_note(THROWN);
            }
            // An alias's type is resolved at each use.
            let told = |x: &Diagnostic| x.message == d.message && at(x) == at(&d);
            if !self.all_diags().any(told) {
                self.error(d);
            }
        }
    }

    /// Is `t`, std's type `name` written with `args`, one with its errors last, which it takes no more
    /// ([`takes`])? They are reported, and the type is what it is without them.
    pub(crate) fn errors_left_out(
        &mut self,
        name: &str,
        want: usize,
        args: &[TyId],
        t: &TypeExpr,
    ) -> bool {
        let K::Named { args: given, .. } = &t.kind else {
            return false;
        };
        let (Some(note), Some(&ty)) = (note(name, given), args.last()) else {
            return false;
        };
        if args.len() != want + 1 || !crate::throws::common::common().types {
            return false;
        }
        self.error_argument(ErrorArgument {
            ty,
            span: t.span,
            note,
        });
        true
    }

    /// Did a function with the parameters `params` take the type of its errors as its last type
    /// argument: one of std's that is given a function, a promise or an async iterable?
    pub(crate) fn took_errors(&self, params: &[ParamSig]) -> bool {
        let throws = |t: TyId| {
            let t = self.ty.opt_payload(t).unwrap_or(t);
            match self.ty.kind(t) {
                TyKind::FnPtr { .. } | TyKind::Promise(..) => true,
                TyKind::Adt(d, _) | TyKind::Dyn(d, _) => {
                    (self.protocol_type(*d)).is_some_and(|n| n.starts_with("Async"))
                }
                _ => false,
            }
        };
        let std = |s: Span| (self.modules.iter()).any(|m| m.is_std && m.file == s.file);
        crate::throws::common::common().types
            && params.iter().any(|p| throws(p.ty))
            && params.first().is_some_and(|p| std(p.span))
    }

    /// The arguments written before base classes were known.
    pub(crate) fn check_deferred_error_arguments(&mut self) {
        for a in std::mem::take(&mut self.deferred_arguments.errors) {
            self.error_argument(a);
        }
    }

    /// Is `t` `never`, a class extending `Error`, or a union of such classes?
    pub(crate) fn names_only_errors(&mut self, t: TyId) -> bool {
        let of = self.union_members(t).unwrap_or_else(|| vec![t]);
        let class = |m: &TyId| crate::error_message::error_class(self, *m).is_some();
        self.ty.is_bottom(t) || !of.is_empty() && of.iter().all(class)
    }

    /// `sig`'s type parameters that only say what is thrown ([`error_only`]) read as `Error` in `env`,
    /// which is also what a call that doesn't say them has: `defaults`, by type parameter.
    pub(crate) fn error_params(
        &mut self,
        sig: &ast::FnSig,
        env: &mut TyEnv,
        defaults: Option<&mut Vec<Option<TyId>>>,
    ) {
        if self.scopes[env.module].is_std || !crate::throws::common::common().types {
            return;
        }
        let names = self.error_only(sig, env.module);
        if names.is_empty() {
            return;
        }
        // One that must extend a class is that class.
        let mut errors = vec![];
        for n in names {
            let bound = sig.generics.iter().find(|g| g.name.name == n);
            let error = match bound.and_then(|g| g.bounds.first()) {
                Some(b) => Some(self.resolve_type(b, env)),
                None => self.common_error(),
            };
            errors.extend(error.map(|e| (n, e)));
        }
        let at = |n: &String| env.params.iter().rposition(|p| p == n);
        if let Some(defaults) = defaults {
            defaults.resize(env.params.len(), None);
            for (n, error) in &errors {
                if let Some(i) = at(n) {
                    defaults[i] = Some(*error);
                }
            }
        }
        env.locals.extend(errors);
    }

    /// Is `item` a type that std declares?
    fn item_of_std(&self, item: Item) -> bool {
        let module = match item {
            Item::Alias(a) => self.aliases[a as usize].module,
            Item::Def(d) => match &self.info[d.0 as usize] {
                DefInfo::Adt(a) => a.module,
                DefInfo::Iface(i) => i.module,
                _ => return false,
            },
        };
        self.scopes[module].is_std
    }

    /// The type parameters of `sig` written as a std type's errors, and else only in `throws`.
    fn error_only(&self, sig: &ast::FnSig, module: usize) -> Vec<String> {
        let free = |g: &&ast::GenericParam| g.default.is_none();
        let mut names = vec![];
        for g in sig.generics.iter().filter(free) {
            let mut m = Mentions {
                name: &g.name.name,
                as_errors: 0,
                thrown: 0,
                all: 0,
                std_type: &|n, at| {
                    (self.lookup_type_path_at(module, n, at)).is_none_or(|i| self.item_of_std(i))
                },
                error_param: &|n, at, k| {
                    let of = match self.lookup_type_path_at(module, n, at) {
                        Some(Item::Alias(a)) => DefaultsOf::Alias(a),
                        Some(Item::Def(d)) => DefaultsOf::Def(d),
                        None => return false,
                    };
                    self.is_error_param(of, k)
                },
            };
            let params = sig.params.iter().map(|p| &p.ty);
            for t in params.chain(&sig.ret).chain(sig.this_param.as_deref()) {
                m.walk(t);
            }
            for t in sig.generics.iter().flat_map(|o| &o.bounds) {
                m.walk(t);
            }
            if m.as_errors > 0 && m.all == m.as_errors + m.thrown {
                names.push(g.name.name.clone());
            }
        }
        names
    }
}

/// How often a signature's types say the type parameter `name`.
struct Mentions<'m> {
    name: &'m str,
    /// As the errors of a std type.
    as_errors: usize,
    /// In a function type's `throws`.
    thrown: usize,
    all: usize,
    /// Is the type of this name here std's?
    std_type: &'m dyn Fn(&[ast::Ident], Span) -> bool,
    /// Does this type argument of the type of this name only name errors (`crate::error_params`)?
    error_param: &'m dyn Fn(&[ast::Ident], Span, usize) -> bool,
}

impl Mentions<'_> {
    fn walk(&mut self, t: &TypeExpr) {
        walk_type_expr(t, self);
    }

    /// The mentions in `t` alone.
    fn within(&self, t: &TypeExpr) -> usize {
        let mut m = Mentions {
            as_errors: 0,
            thrown: 0,
            all: 0,
            ..*self
        };
        m.walk(t);
        m.all
    }
}

impl<'a> Visit<'a> for Mentions<'_> {
    fn ty(&mut self, t: &'a TypeExpr) {
        match &t.kind {
            K::Named { path, args } => {
                let name = path.last().map_or("", |p| p.name.as_str());
                let own = path.len() == 1 && args.is_empty() && name == self.name;
                self.all += usize::from(own);
                let errors = named_errors(name, args);
                if let Some(e) = errors.filter(|_| (self.std_type)(path, t.span)) {
                    self.as_errors += self.within(e);
                } else {
                    for (i, a) in args.iter().enumerate() {
                        if (self.error_param)(path, t.span, i) {
                            self.as_errors += self.within(a);
                        }
                    }
                }
            }
            K::Function {
                throws: Some(e), ..
            } => self.thrown += self.within(e),
            _ => {}
        }
    }
}

/// The warning of one place.
pub(crate) fn warned(span: Span, note: String) -> Diagnostic {
    let next = "The next version refuses it";
    Diagnostic::warning(WARNED, span).with_note(format!("{note}. {next}"))
}

fn at(d: &Diagnostic) -> Option<Span> {
    d.labels.first().map(|l| l.span)
}

/// Of the warnings in the files of a package (`package`: how to name it, for one that was fetched), one
/// line for each package, without a place. Those of other files stay, one a file.
pub fn one_a_package(
    diags: &mut Vec<Diagnostic>,
    mut package: impl FnMut(FileId) -> Option<String>,
) {
    merge(diags);
    let mut named: Vec<String> = vec![];
    diags.retain_mut(|d| {
        let ours = d.severity == Severity::Warning && d.message.starts_with(WARNED);
        let Some(name) = at(d).filter(|_| ours).and_then(|s| package(s.file)) else {
            return true;
        };
        if named.contains(&name) {
            return false;
        }
        d.message = format!(
            "the package `{name}` names errors in types, as in `Promise<T, MyError>`: it needs a newer version before the next velt"
        );
        d.labels.clear();
        d.notes.clear();
        named.push(name);
        true
    });
}

/// One warning a file of those of each place, at the first, with their number.
pub(crate) fn merge(diags: &mut Vec<Diagnostic>) {
    let place = |d: &Diagnostic| {
        let ours = d.severity == Severity::Warning && d.message == WARNED;
        at(d).filter(|_| ours)
    };
    let mut files: FxHashMap<FileId, Vec<Span>> = FxHashMap::default();
    // The files with one that is no error, which the warning that stays says.
    let mut thrown = FxHashSet::default();
    for d in diags.iter() {
        let Some(s) = place(d) else { continue };
        files.entry(s.file).or_default().push(s);
        if d.notes.iter().any(|n| n == THROWN) {
            thrown.insert(s.file);
        }
    }
    for spans in files.values_mut() {
        spans.sort_unstable_by_key(|s| (s.lo, s.hi));
        spans.dedup();
    }
    diags.retain_mut(|d| {
        let Some(s) = place(d) else { return true };
        let spans = files.get_mut(&s.file);
        let Some(spans) = spans.filter(|v| v.first() == Some(&s)) else {
            return false;
        };
        d.message = match spans.len() - 1 {
            0 => WARNED.to_string(),
            1 => format!("{WARNED}, and in 1 other place of this file"),
            n => format!("{WARNED}, and in {n} other places of this file"),
        };
        spans.clear();
        if thrown.contains(&s.file) && !d.notes.iter().any(|n| n == THROWN) {
            d.notes.push(THROWN.into());
        }
        true
    });
}
