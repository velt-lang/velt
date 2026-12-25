//! An object of a class that extends `Base<string>` held as a `Base<any>`,
//! `Base<unknown>` or `Base<string | number>` (#5867: validators, codecs or columns of different types in one container):
//!
//! ```ts ignore
//! abstract class Base<T> { abstract parse(v: unknown): T; }
//! class Str extends Base<string> { parse(v: unknown): string { return String(v); } }
//! const shape: Record<string, Base<any>> = { a: new Str() };
//! ```
//!
//! Code made for a `Base<any>` can't run on a `Base<string>`: a `T` is laid out and passed
//! differently. An interface value converts, though (`body::expr::iface_adapt`), and is the same
//! object. So when a check fails and found such a conversion ([`Refused`]'s `wider`), the program is
//! checked again with an interface beside the class that has its public members, which the class
//! implements ([`with_views`]), and a written `Base<any>` is that interface ([`Ctx::view_type`]).
//! The second check counts only when it finds no error: else the first one's errors stand. A
//! program that checks at once is not checked with views, unless it reads such an object as a
//! constraint's `Base<any>` ([`wanted`]).

use rustc_hash::FxHashMap;
use velt_common::Span;
use velt_syntax::ast::{self, TypeExprKind as K};

use crate::any::Dynamic;
use crate::body::FnCx;
use crate::ctx::{Ctx, Item};
use crate::defs::DefInfo;
use crate::hir::{self, DefId, ExprKind, Nothing, TyId, TyKind};
use crate::script_locals::Refused;
use crate::SourceModule;

/// What the name of a class's view ends with, after the class's own.
const VIEW: &str = "#view";

/// A class to check the program again with a view of.
#[derive(Clone)]
pub(crate) struct Wider {
    /// Where its name is.
    class: Span,
    /// The results the bodies of its methods give, where none is written, by the method's name.
    results: FxHashMap<String, ast::TypeExpr>,
}

/// The classes the failed check `cx` asks for ([`Ctx::note_wider_base`]).
pub(crate) fn wider(cx: &Ctx) -> Vec<Wider> {
    described(cx, cx.wider_bases.iter().copied())
}

/// The classes a check without errors asks for: those whose object a value of a type parameter is
/// read as (`s[k]` with `S extends { [k: string]: Base<any> }`), when the program has a subclass at
/// other type arguments, whose object is refused there at run time.
pub(crate) fn wanted(cx: &Ctx) -> Refused {
    let extended = |d: &DefId| {
        cx.info.iter().any(|i| {
            let base = match i {
                DefInfo::Adt(a) => a.base,
                _ => None,
            };
            matches!(base.map(|b| cx.ty.kind(b)), Some(TyKind::Adt(b, args))
                if b == d && args.iter().all(|t| cx.dynamic(*t).is_none()))
        })
    };
    let found = cx.read_bases.iter().copied().filter(extended);
    Refused {
        wider: described(cx, found),
        ..Refused::default()
    }
}

fn described(cx: &Ctx, classes: impl Iterator<Item = DefId>) -> Vec<Wider> {
    classes
        .filter_map(|d| cx.adt(d))
        .filter_map(|a| {
            let decl = a.decl.get()?;
            let inferred = decl.methods.iter().filter(|m| m.decl.sig.ret.is_none());
            let results = inferred.filter_map(|m| {
                let name = &m.decl.sig.name;
                let r = a.methods.get(&name.name)?;
                let ret = cx.try_fn(r.def)?.ret;
                Some((
                    name.name.clone(),
                    written(cx, ret, &decl.generics, name.span)?,
                ))
            });
            Some(Wider {
                class: decl.name.span,
                results: results.collect(),
            })
        })
        .collect()
}

/// `t` as it is written in a class with the type parameters `generics`, for the types a short
/// method gives; `None` for another.
fn written(cx: &Ctx, t: TyId, generics: &[ast::GenericParam], span: Span) -> Option<ast::TypeExpr> {
    let of = |t: TyId| written(cx, t, generics, span);
    if let Some(p) = cx.ty.opt_payload(t) {
        let nothing = match cx.ty.nothing_of(t)? {
            Nothing::Null => "null",
            Nothing::Undefined => "undefined",
            Nothing::Both => return None,
        };
        let members = vec![of(p)?, named(nothing, vec![], span)];
        return Some(ast::TypeExpr {
            kind: K::Union(members),
            span,
        });
    }
    let name = match cx.ty.kind(t) {
        TyKind::Str => "string",
        TyKind::Bool => "boolean",
        TyKind::Unit => "void",
        TyKind::Float(_) if t == cx.ty.f64 => "number",
        TyKind::Param(n) => &generics.get(*n as usize)?.name.name,
        TyKind::Dyn(..) => match cx.dynamic(t)? {
            Dynamic::Any => "any",
            Dynamic::Unknown => "unknown",
            _ => return None,
        },
        TyKind::Array(e) => {
            return Some(ast::TypeExpr {
                kind: K::Array(Box::new(of(*e)?)),
                span,
            })
        }
        _ => return None,
    };
    Some(named(name, vec![], span))
}

/// Checks `modules` with `check`, and again with views of the classes a failed check asks for.
pub(crate) fn check<T>(
    modules: &[SourceModule],
    mut check: impl FnMut(&[SourceModule]) -> (T, Refused),
) -> (T, Refused) {
    let first = check(modules);
    let mut wider = first.1.wider.clone();
    // A view may show the next conversion: once more with it.
    for _ in 0..3 {
        if wider.is_empty() {
            return first;
        }
        let Some(viewed) = with_views(modules, &wider) else {
            return first;
        };
        let second = check(&viewed);
        if !second.1.failed {
            return second;
        }
        let known = |w: &Wider| wider.iter().any(|k| k.class == w.class);
        let more: Vec<Wider> = (second.1.wider.into_iter()).filter(|w| !known(w)).collect();
        if more.is_empty() {
            return first;
        }
        wider.extend(more);
    }
    first
}

/// The modules with a view beside each of `classes`, in the program's own modules. `None`: there
/// is none.
fn with_views(modules: &[SourceModule], classes: &[Wider]) -> Option<Vec<SourceModule>> {
    let mut found = false;
    let out = modules
        .iter()
        .map(|m| {
            let mut items = m.ast.items.clone();
            let mut views = vec![];
            if !m.is_std {
                for item in &mut items {
                    let ast::ItemKind::Class(d) = &mut item.kind else {
                        continue;
                    };
                    let Some(w) = classes.iter().find(|w| w.class == d.name.span) else {
                        continue;
                    };
                    views.push(ast::Item {
                        kind: ast::ItemKind::Interface(view_of(d, w)),
                        exported: item.exported,
                        span: item.span,
                    });
                    d.implements.push(self_type(d, &view_name(&d.name.name)));
                }
            }
            found |= !views.is_empty();
            items.extend(views);
            SourceModule {
                path: m.path.clone(),
                is_std: m.is_std,
                package: m.package.clone(),
                extra: m.extra,
                worker_class: m.worker_class,
                file: m.file,
                ast: ast::Module {
                    items,
                    span: m.ast.span,
                    jsx_import_source: m.ast.jsx_import_source.clone(),
                    typescript: m.ast.typescript,
                    value_catches: m.ast.value_catches.clone(),
                    fn_names: m.ast.fn_names.clone(),
                },
                imports: m.imports.clone(),
                jsx_runtime: m.jsx_runtime.clone(),
                lazy_bodies: m.lazy_bodies.clone(),
            }
        })
        .collect();
    found.then_some(out)
}

fn view_name(class: &str) -> String {
    format!("{class}{VIEW}")
}

/// `name<T, …>` with the type parameters of class `d`.
fn self_type(d: &ast::TypeDecl, name: &str) -> ast::TypeExpr {
    let span = d.name.span;
    let args = d.generics.iter().map(|g| named(&g.name.name, vec![], span));
    named(name, args.collect(), span)
}

fn named(name: &str, args: Vec<ast::TypeExpr>, span: Span) -> ast::TypeExpr {
    let path = vec![ident(name, span)];
    ast::TypeExpr {
        kind: K::Named { path, args },
        span,
    }
}

fn ident(name: &str, span: Span) -> ast::Ident {
    ast::Ident {
        name: name.to_string(),
        span,
    }
}

/// The interface of class `d`'s public members. One it can't have (a generic or overloaded
/// method, a parameter with a default) is left out: using it is an error then.
fn view_of(d: &ast::TypeDecl, w: &Wider) -> ast::InterfaceDecl {
    let fields = d.fields.iter().filter(|f| {
        !f.is_static
            && !f.is_private
            && !f.is_protected
            && !f.name.is_private_name()
            && !f.declared_only
    });
    let methods = d.methods.iter().filter(|m| {
        let s = &m.decl.sig;
        let plain = |p: &ast::Param| p.default.is_none() || p.optional || p.rest;
        !m.is_static
            && !m.is_private
            && !m.is_protected
            && !s.name.is_private_name()
            && s.generics.is_empty()
            && m.decl.overloads.is_empty()
            && s.params.iter().all(plain)
            && (s.ret.is_some() || m.is_setter || w.results.contains_key(&s.name.name))
    });
    ast::InterfaceDecl {
        name: ident(&view_name(&d.name.name), d.name.span),
        generics: d.generics.clone(),
        extends: vec![],
        fields: fields
            .map(|f| ast::Field {
                default: None,
                decorators: vec![],
                ..f.clone()
            })
            .collect(),
        methods: methods.map(|m| method_of(m, w)).collect(),
        call_sigs: vec![],
    }
}

fn method_of(m: &ast::Method, w: &Wider) -> ast::InterfaceMethod {
    let mut sig = m.decl.sig.clone();
    sig.is_async = false;
    sig.decorators.clear();
    if sig.ret.is_none() && !m.is_setter {
        sig.ret = w.results.get(&sig.name.name).cloned();
    }
    ast::InterfaceMethod {
        sig,
        body: None,
        is_getter: m.is_getter,
        is_setter: m.is_setter,
    }
}

impl Ctx<'_> {
    /// `C<args>` as written of class `d`: its view, when it has one and an argument takes values
    /// of several types.
    pub(crate) fn view_type(&mut self, d: DefId, args: &[TyId]) -> Option<TyId> {
        let a = self.adt(d)?;
        let last = a.decl.get()?.implements.last()?;
        let K::Named { path, .. } = &last.kind else {
            return None;
        };
        let name = path.last().map(|n| n.name.as_str());
        let name = name.filter(|n| n.ends_with(VIEW))?.to_string();
        let module = a.module;
        if !args.iter().any(|t| self.takes_more(*t)) {
            return None;
        }
        let Item::Def(view) = self.lookup_item(module, &name)? else {
            return None;
        };
        Some(self.ty.intern(TyKind::Dyn(view, args.to_vec())))
    }

    /// Is `t` a type argument that takes values of several types?
    fn takes_more(&mut self, t: TyId) -> bool {
        self.dynamic(t).is_some()
            || self.ty.opt_payload(t).is_some()
            || self.union_members(t).is_some()
    }

    /// Is interface `d` a class's view?
    pub(crate) fn is_view(&self, d: DefId) -> bool {
        self.iface(d).is_some_and(|i| i.name.ends_with(VIEW))
    }

    /// The class type a view stands for, where only a class will do (`extends Base<any>`).
    pub(crate) fn viewed_class(&mut self, t: TyId) -> TyId {
        let TyKind::Dyn(view, args) = self.ty.kind(t).clone() else {
            return t;
        };
        let class = self.iface(view).and_then(|i| {
            let name = i.name.strip_suffix(VIEW)?;
            self.lookup_item(i.module, name)
        });
        match class {
            Some(Item::Def(d)) => self.ty.intern(TyKind::Adt(d, args)),
            _ => t,
        }
    }

    /// Notes that a value of a type parameter is read as a `t`.
    pub(crate) fn note_read_base(&mut self, t: TyId) {
        let t = self.ty.opt_payload(t).unwrap_or(t);
        let TyKind::Adt(class, args) = self.ty.kind(t).clone() else {
            return;
        };
        if args.iter().any(|t| self.takes_more(*t)) && self.is_program_class(class) {
            self.read_bases.insert(class);
        }
    }

    fn is_program_class(&self, d: DefId) -> bool {
        self.adt(d)
            .is_some_and(|a| !self.scopes[a.module].is_std && a.decl.is_some())
    }

    /// Notes that an object of type `from`, a subclass of one of `to`'s class at other type
    /// arguments, was to be a `to`.
    pub(crate) fn note_wider_base(&mut self, base: TyId, to: TyId) {
        let TyKind::Adt(class, args) = self.ty.kind(to).clone() else {
            return;
        };
        let same = matches!(self.ty.kind(base), TyKind::Adt(d, _) if *d == class);
        if !same || !args.iter().any(|t| self.takes_more(*t)) {
            return;
        }
        if self.is_program_class(class) {
            self.wider_bases.insert(class);
        }
    }

    /// Why an object of the class type `found`, a subclass of one of `expected`'s class at other
    /// type arguments, is no `expected`, with the way out.
    pub(crate) fn wider_base_note(&mut self, expected: TyId, found: TyId) -> Option<String> {
        let TyKind::Adt(class, args) = self.ty.kind(expected).clone() else {
            return None;
        };
        if !args.iter().any(|t| self.takes_more(*t)) {
            return None;
        }
        let mut base = found;
        for _ in 0..64 {
            base = self.base_of(base)?;
            if matches!(self.ty.kind(base), TyKind::Adt(d, _) if *d == class) {
                break;
            }
        }
        let (e, f, b) = (
            self.display(expected),
            self.display(found),
            self.display(base),
        );
        (base != expected).then(|| {
            format!("`{f}` is a `{b}`, and not every use of a `{e}` works on one yet: declare an interface with the methods they share, which the class implements, and use its type instead (`interface I<T> {{ … }}`, `I<any>`)")
        })
    }
}

impl FnCx<'_, '_> {
    /// `h`, an object of a subclass of the class type `exp`, as an `exp`. `Err(h)` for another; a
    /// subclass of `exp`'s class at other type arguments is noted ([`Ctx::note_wider_base`]).
    pub(crate) fn upcast(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        let mut cur = h.ty;
        for _ in 0..64 {
            match self.cx.base_of(cur) {
                Some(b) if b == exp => {
                    let span = h.span;
                    return Ok(self.mk(ExprKind::Upcast(Box::new(h)), exp, span));
                }
                Some(b) => {
                    self.cx.note_wider_base(b, exp);
                    cur = b
                }
                None => break,
            }
        }
        Err(h)
    }
}
