//! A union that holds a recursive union alias inside the alias's own body (#5837): `T | number`
//! in `type T = string | (T | number)[]`. A union is its members' ([`Ctx::union_with`]), but
//! `T` has none until its body is resolved (`crate::recursive_unions`), so such a union gets a
//! definition of its own first, as the alias does, and `T`'s members beside its own once `T` has
//! them. One whose own members `T` has too (`T | string` there) is `T`.

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::{DefInfo, EnumInfo, Generics, VariantInfo};
use crate::hir::{DefId, TyId, TyKind};

/// What a check keeps while recursive union aliases are resolved.
#[derive(Clone, Default)]
pub(crate) struct OpenUnions {
    /// The union enums without members yet, with the members a pass before found.
    aliases: Vec<(DefId, Vec<TyId>)>,
    unions: Vec<OpenUnion>,
}

/// A union of some of [`OpenUnions::aliases`] and other members.
#[derive(Clone)]
struct OpenUnion {
    def: DefId,
    aliases: Vec<DefId>,
    rest: Vec<TyId>,
}

impl Ctx<'_> {
    /// The alias's union `d` is being resolved; `known`: members it is known to have.
    pub(crate) fn open_alias(&mut self, d: DefId, known: Vec<TyId>) {
        self.open_unions.aliases.push((d, known));
    }

    /// Is a union that holds `d` one whose other members are all among `members`, those `d` turned
    /// out to have? Then resolved again with them, it is `d`.
    pub(crate) fn open_union_is_alias(&self, d: DefId, members: &[TyId]) -> bool {
        (self.open_unions.unions.iter())
            .any(|u| u.aliases == [d] && u.rest.iter().all(|t| members.contains(t)))
    }

    /// Is `t` a union still open that holds the alias's union `core`?
    pub(crate) fn open_union_holds(&self, t: TyId, core: TyId) -> bool {
        let def = |t: TyId| match self.ty.kind(t) {
            TyKind::Adt(d, _) => Some(*d),
            _ => None,
        };
        let (Some(u), Some(core)) = (def(t), def(core)) else {
            return false;
        };
        (self.open_unions.unions.iter()).any(|o| o.def == u && o.aliases.contains(&core))
    }

    /// The union of `members`, written with their unions, whose other members are `rest`, where one
    /// of `members` is an alias's union that has no members yet.
    pub(crate) fn open_union(&mut self, members: &[TyId], rest: &[TyId]) -> Option<TyId> {
        if self.open_unions.aliases.is_empty() {
            return None;
        }
        let mut aliases: Vec<DefId> = vec![];
        let mut rest = rest.to_vec();
        for &m in members {
            let t = self.ty.opt_payload(m).unwrap_or(m);
            let TyKind::Adt(d, _) = *self.ty.kind(t) else {
                continue;
            };
            let open = self.open_unions.aliases.iter().find(|(a, _)| *a == d);
            if let Some((_, known)) = open {
                rest.retain(|t| !known.contains(t));
                if !aliases.contains(&d) {
                    aliases.push(d);
                }
            }
        }
        if aliases.is_empty() {
            return None;
        }
        if let ([d], []) = (&aliases[..], &rest[..]) {
            return Some(self.ty.intern(TyKind::Adt(*d, vec![])));
        }
        aliases.sort_by_key(|d| d.0);
        let same = |u: &&OpenUnion| {
            u.aliases == aliases
                && u.rest.len() == rest.len()
                && u.rest.iter().all(|t| rest.contains(t))
        };
        if let Some(d) = self.open_unions.unions.iter().find(same).map(|u| u.def) {
            return Some(self.ty.intern(TyKind::Adt(d, vec![])));
        }
        let names = |cx: &Self, qualified: bool| {
            let alias = |d: &DefId| match cx.enum_info(*d) {
                Some(e) if qualified => e.qual_name.clone(),
                Some(e) => e.name.clone(),
                None => String::new(),
            };
            let of: Vec<String> = aliases.iter().map(alias).collect();
            let rest = rest.iter().map(|t| cx.display(*t));
            of.into_iter().chain(rest).collect::<Vec<_>>().join(" | ")
        };
        let name = names(self, false);
        let info = EnumInfo {
            name: name.clone(),
            qual_name: names(self, true),
            span: Span::DUMMY,
            generics: Generics::default(),
            variants: vec![],
            is_union: true,
            decl: None,
        };
        let def = self.alloc_def(Span::DUMMY, DefInfo::Enum(Box::new(info)));
        self.open_unions
            .unions
            .push(OpenUnion { def, aliases, rest });
        let t = self.ty.intern(TyKind::Adt(def, vec![]));
        // Shown as written: its members hold it, so they can't be listed without end.
        self.alias_names.insert(t, name);
        Some(t)
    }

    /// The alias's union `d` is resolved: the unions that hold it get its members, once every
    /// alias they hold has its own.
    pub(crate) fn close_alias(&mut self, d: DefId) {
        self.open_unions.aliases.retain(|(a, _)| *a != d);
        let still = |a: &DefId| self.open_unions.aliases.iter().any(|(b, _)| a == b);
        let (open, done): (Vec<_>, Vec<_>) = (std::mem::take(&mut self.open_unions.unions))
            .into_iter()
            .partition(|u| u.aliases.iter().any(still));
        self.open_unions.unions = open;
        for u in done {
            let mut members = u.rest.clone();
            for a in &u.aliases {
                let of = self.enum_info(*a).map(|e| e.variants.clone());
                for v in of.unwrap_or_default() {
                    if !members.contains(&v.payload[0]) {
                        members.push(v.payload[0]);
                    }
                }
            }
            let members = self.union_order(members);
            let variants = (members.iter().enumerate())
                .map(|(i, &t)| VariantInfo {
                    name: self.display(t),
                    payload: vec![t],
                    discriminant: i as i64,
                    str_value: None,
                })
                .collect();
            if let DefInfo::Enum(e) = &mut self.info[u.def.0 as usize] {
                e.variants = variants;
            }
            self.unions.entry(members).or_insert(u.def);
        }
    }

    /// The unions opened while alias's union `d` was resolved are not used: `d` is resolved again.
    pub(crate) fn drop_alias(&mut self, d: DefId) {
        self.open_unions.aliases.retain(|(a, _)| *a != d);
        let unused = |u: &OpenUnion| u.aliases.contains(&d);
        for u in self.open_unions.unions.iter().filter(|u| unused(u)) {
            if let DefInfo::Enum(e) = &mut self.info[u.def.0 as usize] {
                e.qual_name.push_str("<unused>");
            }
        }
        self.open_unions.unions.retain(|u| !unused(u));
    }
}
