//! An enum used as a value (`Object.values(Color)`, `for (const k in N)`, `Color[key]`, `N[0]`,
//! #6080): the object TypeScript compiles it to. Before checking, each enum of the program whose
//! name some code uses as a value gets it as a constant beside it, under a name no source can
//! spell; a numeric one also the names of its members by value:
//!
//! ```text
//! enum Dir { Up = "up" }     const <enum Dir> = { Up: Dir.Up };
//! enum N { A, B = 5 }        const <enum N> = { "0": "A", "5": "B", A: N.A, B: N.B };
//!                            const <names N>: Record<number, string> = { "0": "A", "5": "B" };
//! ```
//!
//! The enum's name as a value is the first ([`Ctx::enum_object`]). `N[x]` reads the second, where a
//! number that is no member's gives `undefined`, as in JavaScript: written `<names N>[x]` here,
//! which is `N[x]` again where `N` is no enum, or `x` a member's name (`N[k]` with `k: keyof typeof
//! N`, [`FnCx::enum_index`]). `typeof N` is the object type of the members alone, as TypeScript's
//! keys of it are.

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E, ItemKind as I};
use velt_syntax::visit::{self, Visit};

use crate::ast_walk_mut::{walk_expr, MutWalk};
use crate::body::FnCx;
use crate::collect::shapes::{const_int, const_str};
use crate::ctx::{Ctx, Item};
use crate::hir::{DefId, TyId, TyKind};
use crate::SourceModule;

const OBJECT: &str = "<enum ";
const NAMES: &str = "<names ";

/// The program with the constants of the enums it uses as values (`None`: it uses none so).
pub(crate) fn rewrite(modules: &[SourceModule]) -> Option<Vec<SourceModule>> {
    let own = || modules.iter().filter(|m| !m.is_std);
    let enums: FxHashSet<&str> = own()
        .flat_map(|m| &m.ast.items)
        .filter_map(|i| match &i.kind {
            I::Enum(e) => Some(e.name.name.as_str()),
            _ => None,
        })
        .collect();
    if enums.is_empty() {
        return None;
    }
    // The enums' names as each module has them (`import { N as M }`).
    let mut used: FxHashSet<String> = FxHashSet::default();
    let mut uses = vec![];
    for m in modules {
        let mut u = Uses::default();
        if !m.is_std {
            visit::walk_module(&m.ast, &mut u);
        }
        let mut here = false;
        for (as_value, members) in u.named.values() {
            here |= as_value > members;
        }
        let mut names: Vec<(String, String)> = vec![];
        if here {
            for i in &m.ast.items {
                let I::Import(import) = &i.kind else { continue };
                for n in &import.names {
                    let local = n.alias.as_ref().unwrap_or(&n.name);
                    names.push((local.name.clone(), n.name.name.clone()));
                }
            }
        }
        let source = |local: &str| {
            let alias = names.iter().find(|(l, _)| l == local);
            alias.map_or(local.to_string(), |(_, n)| n.clone())
        };
        let mut read = false;
        for (local, (as_value, members)) in &u.named {
            let name = source(local);
            // A default import may be any enum.
            let known = enums.contains(name.as_str()) || name == "default";
            if as_value > members && known {
                read = true;
                match name == "default" {
                    true => used.extend(enums.iter().map(|e| e.to_string())),
                    false => drop(used.insert(name)),
                }
            }
        }
        uses.push(read);
    }
    if used.is_empty() {
        return None;
    }
    let mut out = modules.to_vec();
    for (m, read) in out.iter_mut().zip(uses).filter(|(m, _)| !m.is_std) {
        if read {
            m.ast.items.iter_mut().for_each(|i| Rw.item(i));
        }
        let mut items = Vec::with_capacity(m.ast.items.len());
        for i in std::mem::take(&mut m.ast.items) {
            let made = match &i.kind {
                I::Enum(e) if used.contains(&e.name.name) => constants(e, i.span),
                _ => vec![],
            };
            items.push(i);
            items.extend(made);
        }
        m.ast.items = items;
    }
    Some(out)
}

/// [`crate::init_this::rewrite`], then [`rewrite`].
pub(crate) fn after_initializers(modules: &[SourceModule]) -> Option<Vec<SourceModule>> {
    let inits = crate::init_this::rewrite(modules);
    rewrite(inits.as_deref().unwrap_or(modules)).or(inits)
}

/// Per name: how often it is an expression, and how often the object of a member (`N.A`, which
/// needs no object).
#[derive(Default)]
struct Uses {
    named: std::collections::BTreeMap<String, (u32, u32)>,
}

impl<'a> Visit<'a> for Uses {
    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Ident(id) => self.named.entry(id.name.clone()).or_default().0 += 1,
            E::Member { object, .. } => {
                if let E::Ident(id) = &object.kind {
                    self.named.entry(id.name.clone()).or_default().1 += 1;
                }
            }
            _ => {}
        }
    }
}

/// `N[x]` as `<names N>[x]`, also of a name that is no enum (module docs).
struct Rw;

impl MutWalk for Rw {
    fn expr(&mut self, e: &mut ast::Expr) {
        if let E::Index { object, index, .. } = &mut e.kind {
            let named = matches!(index.kind, E::Lit(ast::Lit::Str(_)));
            if let (E::Ident(id), false) = (&mut object.kind, named) {
                let first = id.name.chars().next();
                if first.is_some_and(|c| c.is_uppercase()) {
                    id.name = format!("{NAMES}{}>", id.name);
                }
            }
        }
        walk_expr(self, e);
    }
}

/// The constants of enum `e` (module docs); none when a member's value is an error.
fn constants(e: &ast::EnumDecl, span: Span) -> Vec<ast::Item> {
    let at = e.name.span;
    let mk = |kind| ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span: at,
    };
    let ident = |name: String| ast::Ident { name, span: at };
    let text = |s: &str| mk(E::Lit(ast::Lit::Str(s.to_string())));
    let strings = (e.variants.iter()).any(|v| {
        v.discriminant
            .as_ref()
            .is_some_and(|d| const_str(d).is_some())
    });
    let (mut object, mut names) = (vec![], vec![]);
    let mut next = 0i64;
    for v in &e.variants {
        let name = &v.name.name;
        let member = mk(E::Member {
            object: Box::new(mk(E::Ident(e.name.clone()))),
            prop: v.name.clone(),
            optional: false,
        });
        object.push(ast::ObjectProp::KeyValue(ident(name.clone()), member));
        if strings {
            continue;
        }
        let value = match &v.discriminant {
            Some(d) => match const_int(d) {
                Some(n) => n,
                None => return vec![],
            },
            None => next,
        };
        next = value.wrapping_add(1);
        let key = || ident(value.to_string());
        object.push(ast::ObjectProp::KeyValue(key(), text(name)));
        names.push(ast::ObjectProp::KeyValue(key(), text(name)));
    }
    let constant = |name: String, ty, props| ast::Item {
        kind: I::Var(ast::VarDecl {
            kind: ast::VarKind::Const,
            pattern: ast::Pattern {
                id: ast::NodeId(u32::MAX),
                kind: ast::PatternKind::Ident(ident(name)),
                span: at,
            },
            ty,
            init: Some(mk(E::Object(props))),
            span: at,
            c_const: false,
            c_global: None,
        }),
        exported: false,
        span,
    };
    let mut out = vec![constant(format!("{OBJECT}{}>", e.name.name), None, object)];
    if !strings {
        let named = |n: &str, args| ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![ident(n.to_string())],
                args,
            },
            span: at,
        };
        let args = vec![named("number", vec![]), named("string", vec![])];
        let ty = Some(named("Record", args));
        out.push(constant(format!("{NAMES}{}>", e.name.name), ty, names));
    }
    out
}

impl Ctx<'_> {
    /// The enum `d` is, one a program declares.
    pub(crate) fn declared_enum(&self, d: DefId) -> Option<&ast::EnumDecl> {
        self.enum_info(d).filter(|e| !e.is_union)?.decl
    }

    /// The constant with the object of enum `d` (`names`: of its members' names).
    fn enum_constant(&self, d: DefId, prefix: &str) -> Option<DefId> {
        let e = self.enum_info(d)?;
        let module = self.modules.iter().position(|m| m.file == e.span.file)?;
        let name = format!("{prefix}{}>", e.name);
        match self.scopes[module].items.get(&name) {
            Some(Item::Def(d)) => Some(*d),
            _ => None,
        }
    }

    pub(crate) fn enum_object(&self, d: DefId) -> Option<DefId> {
        self.enum_constant(d, OBJECT)
    }

    /// The type `typeof N` of enum `d`: its members.
    pub(crate) fn enum_object_type(&mut self, d: DefId) -> Option<TyId> {
        let decl = self.declared_enum(d)?;
        let names: Vec<String> = decl.variants.iter().map(|v| v.name.name.clone()).collect();
        let file = decl.name.span.file;
        let module = self.modules.iter().position(|m| m.file == file)?;
        let ty = self.ty.intern(TyKind::Adt(d, vec![]));
        let fields: Vec<(String, TyId)> = names.into_iter().map(|n| (n, ty)).collect();
        Some(self.anon_type(&fields, module))
    }
}

/// The name `N` of `<names N>`.
pub(crate) fn names_of(name: &str) -> Option<&str> {
    name.strip_prefix(NAMES)?.strip_suffix('>')
}

impl FnCx<'_, '_> {
    /// `<names N>` as a value: its constant, or else what `N` is.
    pub(crate) fn enum_names(&mut self, id: &ast::Ident) -> Result<DefId, ast::Ident> {
        let name = names_of(&id.name).unwrap_or(&id.name);
        let plain = ast::Ident {
            name: name.to_string(),
            span: id.span,
        };
        if self.lookup_local(name, id.span).is_some() {
            return Err(plain);
        }
        match self.cx.lookup_item_at(self.module, name, id.span) {
            Some(Item::Def(d)) if self.cx.declared_enum(d).is_some() => {
                self.cx.enum_constant(d, NAMES).ok_or(plain)
            }
            _ => Err(plain),
        }
    }

    /// `object[index]` with `object` a `<names N>`: `N[index]` where `N` is no numeric enum or
    /// `index` is a string, and an `index` of the enum itself (`N[N.A]`) as the number it is.
    pub(crate) fn enum_index(
        &mut self,
        object: &ast::Expr,
        index: &ast::Expr,
    ) -> Option<(ast::Expr, ast::Expr)> {
        let E::Ident(id) = &object.kind else {
            return None;
        };
        names_of(&id.name)?;
        let plain = |id: ast::Ident| ast::Expr {
            kind: E::Ident(id),
            ..object.clone()
        };
        let table = match self.enum_names(id) {
            Ok(_) => id.clone(),
            Err(n) => return Some((plain(n), index.clone())),
        };
        let t = self.trial_type(index)?;
        if self.cx.declared_enum_type(t) {
            let number = ast::TypeExpr {
                kind: ast::TypeExprKind::Named {
                    path: vec![ast::Ident {
                        name: "number".to_string(),
                        span: index.span,
                    }],
                    args: vec![],
                },
                span: index.span,
            };
            let kind = E::Cast {
                expr: Box::new(index.clone()),
                ty: number,
            };
            return Some((
                plain(table),
                ast::Expr {
                    kind,
                    ..index.clone()
                },
            ));
        }
        let number = |t: TyId| matches!(self.cx.ty.kind(t), TyKind::Int(_) | TyKind::Float(_));
        match number(t) {
            true => None,
            false => {
                let name = names_of(&table.name)?.to_string();
                let id = ast::Ident {
                    name,
                    span: table.span,
                };
                Some((plain(id), index.clone()))
            }
        }
    }
}

impl Ctx<'_> {
    fn declared_enum_type(&self, t: TyId) -> bool {
        matches!(self.ty.kind(t), TyKind::Adt(d, _) if self.declared_enum(*d).is_some())
    }
}
