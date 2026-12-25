//! Properties of object literals held as an `any` that are written with a value of another type than
//! they have (#6632): `const o: any = { v: 1 }; o.v = "s"`, or `(o as Item).next = null` of an `o`
//! whose `next` is an object. A field of the literal's own type can't take it: the write through the
//! `any` would stop the program, and the cast would be a copy, whose writes are lost. Such a property
//! is an `any` instead, which takes anything.
//!
//! The writes are those through an `any`, by the property's name where the object may get to them, and those to a field of a type that
//! dynamic values are converted to, of an object that is told from a copy. They are known once the
//! bodies are checked: the next round assumes the properties, by their values' spans
//! (`crate::rounds`, `Assumed::loose`), but for those the source shows from the start
//! (`super::loose_guess`).

use rustc_hash::FxHashMap;

use velt_common::Span;
use velt_syntax::ast;

use super::{Known, Write};
use crate::any_iface_sites::std_def;
use crate::body::lazy_std::Assumed;
use crate::body::narrow::nothing_word;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{self, DefId, ExprKind as H, TyId, TyKind};
use crate::object_copies::holders::{Held, Holders};

/// A property of an object literal held as an `any`.
#[derive(Clone)]
pub(crate) struct Property {
    /// Its value's.
    pub(crate) span: Span,
    pub(crate) name: String,
    pub(crate) ty: TyId,
    /// The literal's type.
    pub(crate) of: TyId,
    /// It was taken as one that holds anything already (`super::loose_guess`).
    pub(crate) guessed: bool,
}

/// A value written through an `any` to the member `name`.
#[derive(Clone)]
pub(crate) struct Put {
    pub(crate) name: String,
    /// `None`: `null` or `undefined`.
    pub(crate) ty: Option<TyId>,
    /// The name's.
    pub(crate) span: Span,
}

crate::units::codec::structs! {
    Property { span, name, ty, of, guessed }
    Put { name, ty, span }
}

/// Where the value of a property is: `{ name: value }`, or `{ name }`.
fn value_span(name: &ast::Ident, value: Option<&ast::Expr>) -> Span {
    value.map_or(name.span, |v| v.span)
}

impl FnCx<'_, '_> {
    /// Is property `name` of an object literal held as an `any` one that holds anything (module
    /// docs)?
    pub(crate) fn loose_property(&mut self, name: &ast::Ident, value: Option<&ast::Expr>) -> bool {
        let span = value_span(name, value);
        self.cx.object_impls.views.loose.contains(&span) || self.guessed_loose(span)
    }

    /// Does the source show that the property whose value is at `span` holds anything
    /// (`super::loose_guess`)? Not where an earlier round found that it needn't.
    fn guessed_loose(&mut self, span: Span) -> bool {
        !self.cx.scopes[self.module].is_std
            && !self.cx.object_impls.views.not_loose.contains(&span)
            && self.written_in_module().loose.contains(&span)
    }

    /// Notes the properties `ps` of an object literal of type `of` held as an `any`, whose values
    /// are `values`: with the type of the value where it is only guessed that it holds anything.
    pub(crate) fn note_properties(
        &mut self,
        of: TyId,
        ps: &[(ast::Ident, Option<&ast::Expr>)],
        values: &[hir::Expr],
    ) {
        if self.cx.scopes[self.module].is_std {
            return;
        }
        for ((name, value), h) in ps.iter().zip(values) {
            let span = value_span(name, *value);
            let guessed = self.guessed_loose(span);
            let ty = match &h.kind {
                H::ToDyn { expr, .. } if guessed => expr.ty,
                _ => h.ty,
            };
            if self.cx.dynamic(ty).is_none() {
                self.cx.object_impls.views.properties.push(Property {
                    span,
                    name: name.name.clone(),
                    ty,
                    of,
                    guessed,
                });
            }
        }
    }

    /// Notes the write of `value`, checked as `v`, to the member `target` names of an `any`.
    pub(crate) fn note_loose_write(
        &mut self,
        target: &ast::Expr,
        value: &ast::Expr,
        v: &hir::Expr,
    ) {
        if self.cx.scopes[self.module].is_std {
            return;
        }
        let name = match &target.kind {
            ast::ExprKind::Member { prop, .. } => prop.clone(),
            ast::ExprKind::Index { index, .. } => match &index.kind {
                ast::ExprKind::Lit(ast::Lit::Str(name)) => ast::Ident {
                    name: name.clone(),
                    span: index.span,
                },
                _ => return,
            },
            ast::ExprKind::Paren(inner) => return self.note_loose_write(inner, value, v),
            _ => return,
        };
        let ty = match &v.kind {
            _ if nothing_word(value).is_some() => None,
            H::ToDyn { expr, .. } => Some(expr.ty),
            _ => Some(v.ty),
        };
        if ty.is_some_and(|t| self.cx.dynamic(t).is_some() || self.cx.ty.is_bottom(t)) {
            return;
        }
        self.cx.object_impls.views.put.push(Put {
            name: name.name.clone(),
            ty,
            span: name.span,
        });
    }
}

impl Ctx<'_> {
    /// Did this round find properties (module docs) it didn't assume? They are assumed from the next
    /// one on.
    pub(crate) fn loose_grown(&mut self, assumed: &mut Assumed) -> bool {
        let properties = std::mem::take(&mut self.object_impls.views.properties);
        let put = std::mem::take(&mut self.object_impls.views.put);
        if properties.is_empty() {
            return false;
        }
        let mut named: FxHashMap<&str, Vec<&Property>> = FxHashMap::default();
        for p in &properties {
            named.entry(&p.name).or_default().push(p);
        }
        let mut new: Vec<Span> = vec![];
        // An object with a property that holds anything is a copy at some types where keys come and
        // go (`Ctx::given_pairs`): only what surely stops the program is worth it there.
        let views = &self.object_impls.views;
        let shifting = views.deletes || views.unknown_keys;
        // The writes that don't fit, each with the property.
        let mut misfits: Vec<(&Property, &Put)> = vec![];
        for w in &put {
            for p in named.get(w.name.as_str()).into_iter().flatten() {
                if !self.holds_put(p.ty, w.ty)
                    && (!shifting || self.never_holds(p.ty, w.ty))
                    && !self.read_by_interface(p)
                {
                    misfits.push((p, w));
                }
            }
        }
        self.reached_by_writes(&misfits, &mut new);
        self.loose_through_types(&named, &mut new);
        let guesses = || properties.iter().filter(|p| p.guessed).map(|p| p.span);
        let mut wrong: Vec<Span> = guesses().filter(|s| !new.contains(s)).collect();
        let known: Vec<Span> = guesses().collect();
        new.retain(|s| !assumed.loose.contains(s) && !known.contains(s));
        let grown = !new.is_empty() || !wrong.is_empty();
        assumed.loose.append(&mut new);
        assumed.not_loose.append(&mut wrong);
        for spans in [&mut assumed.loose, &mut assumed.not_loose] {
            spans.sort_unstable_by_key(|s| (s.file.0, s.lo, s.hi));
            spans.dedup();
        }
        grown
    }

    /// The properties of `misfits` whose write may be of their object: another object with a property
    /// of that name keeps its type, which is far cheaper to read once it is cast back
    /// (`crate::element_flow`).
    fn reached_by_writes(&mut self, misfits: &[(&Property, &Put)], new: &mut Vec<Span>) {
        let def = |cx: &Self, p: &Property| match *cx.ty.kind(p.of) {
            TyKind::Adt(d, _) => Some(d),
            _ => None,
        };
        let mut types: Vec<DefId> = (misfits.iter()).filter_map(|(p, _)| def(self, p)).collect();
        types.sort_unstable();
        types.dedup();
        if types.is_empty() {
            return;
        }
        let writes: Vec<crate::object_copies::Write> = (misfits.iter())
            .map(|(_, w)| crate::object_copies::Write {
                ty: None,
                name: w.name.clone(),
                span: w.span,
                dynamic: true,
                checkable: false,
                view: false,
                iface: None,
                holder: None,
            })
            .collect();
        let refs: Vec<_> = writes.iter().collect();
        let reached = crate::element_flow::held_written(self, &types, &refs);
        for (p, w) in misfits {
            let at = def(self, p).and_then(|d| types.binary_search(&d).ok());
            let hit = at.is_some_and(|i| reached[i].iter().any(|x| x.span == w.span));
            if hit && !new.contains(&p.span) {
                new.push(p.span);
            }
        }
    }

    /// The properties written through a type their object is converted to (module docs).
    fn loose_through_types(
        &mut self,
        named: &FxHashMap<&str, Vec<&Property>>,
        new: &mut Vec<Span>,
    ) {
        let writes = &self.object_impls.views.writes;
        let typed = (writes.iter()).any(|w| !w.2 && named.contains_key(w.1.as_str()));
        if !typed || !self.object_impls.views.asked() {
            return;
        }
        let uses = self.view_uses();
        let mut known = Known {
            frozen: Holders::default(),
            dynamic: Held::of(&uses.to_any),
            told: Holders::default(),
        };
        let mut reached: FxHashMap<TyId, bool> = FxHashMap::default();
        for Write {
            at,
            name,
            value,
            delete,
        } in &uses.writes
        {
            let (Some(at), Some(value), false) = (*at, *value, *delete) else {
                continue;
            };
            for p in named.get(name.as_str()).into_iter().flatten() {
                if new.contains(&p.span)
                    || self.read_by_interface(p)
                    || self.dynamic(value).is_some()
                    || self.holds_put(p.ty, Some(value))
                {
                    continue;
                }
                let to = match reached.get(&at) {
                    Some(&r) => r,
                    None => {
                        let r = self.reached_by_conversion(at);
                        reached.insert(at, r);
                        r
                    }
                };
                if to && self.cast_told(p.of, at, &mut known) {
                    new.push(p.span);
                }
            }
        }
    }

    /// Is a dynamic value converted to a type that is or holds `t`?
    fn reached_by_conversion(&mut self, t: TyId) -> bool {
        let mut holders = Holders::default();
        let mut is = |cx: &mut Ctx, x: TyId| x == t || cx.one_type(x, t);
        let views = &self.object_impls.views;
        views.generic || (views.converted().into_iter()).any(|x| holders.holds(self, x, &mut is))
    }

    /// Has an interface with methods that the literal of `p` may implement a field of that name? Its
    /// getter would convert what a property that holds anything has at each read, which refuses
    /// programs that write into it; and the write by that name may be of another object.
    fn read_by_interface(&self, p: &Property) -> bool {
        let has = |name: &str| self.has_field(p.of, name);
        self.info.iter().enumerate().any(|(i, info)| {
            let DefInfo::Iface(x) = info else {
                return false;
            };
            !x.methods.is_empty()
                && x.fields.iter().any(|f| f.name == p.name)
                && x.fields.iter().all(|f| f.optional || has(&f.name))
                && x.methods.iter().all(|m| has(&m.name))
                && !std_def(self, DefId(i as u32))
        })
    }

    /// Does a property of type `have` hold a value of type `v` (`None`: `null` or `undefined`) as it
    /// is?
    fn holds_put(&mut self, have: TyId, v: Option<TyId>) -> bool {
        match v {
            None => self.ty.opt_payload(have).is_some(),
            Some(v) => self.takes_write(have, v) || self.number(have) && self.number(v),
        }
    }

    /// Is no value of type `v` one a property of type `have` holds, nor one that is converted to it?
    fn never_holds(&mut self, have: TyId, v: Option<TyId>) -> bool {
        let Some(v) = v else {
            return true;
        };
        let (have, v) = (self.primitive(have), self.primitive(v));
        matches!((have, v), (Some(h), Some(v)) if h != v)
    }

    fn number(&self, t: TyId) -> bool {
        self.primitive(t) == Some(Primitive::Number)
    }

    /// Which primitives the values of `t` are, all of one kind.
    fn primitive(&self, t: TyId) -> Option<Primitive> {
        use crate::hir::LitValue as L;
        Some(match self.ty.kind(t) {
            TyKind::Int(_) | TyKind::Float(_) => Primitive::Number,
            TyKind::Str => Primitive::Text,
            TyKind::Bool => Primitive::Bool,
            TyKind::Literal(L::Int(..) | L::Float(..)) => Primitive::Number,
            TyKind::Literal(L::Str(_)) => Primitive::Text,
            TyKind::Literal(L::Bool(_)) => Primitive::Bool,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Primitive {
    Number,
    Text,
    Bool,
}
