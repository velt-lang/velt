//! A union that holds a recursive union alias inside the alias's own body (#5837): `T | number`
//! in `type T = string | (T | number)[]`. A union is its members' ([`Ctx::union_with`]), but
//! `T` has none until its body is resolved (`crate::recursive_unions`), so such a union gets a
//! definition of its own first, as the alias does, and `T`'s members beside its own once `T` has
//! them. One whose own members `T` has too (`T | string` there) is `T`, where those are written
//! plainly in `T` ([`Ctx::know_members`]).

use velt_common::Span;
use velt_syntax::ast;

use crate::ctx::{Ctx, Item};
use crate::defs::{DefInfo, EnumInfo, Generics, VariantInfo};
use crate::hir::{DefId, TyId, TyKind};
use crate::resolve::TyEnv;

/// What a check keeps while recursive union aliases are resolved.
#[derive(Clone, Default)]
pub(crate) struct OpenUnions {
    /// The union enums without members yet, with their members known so far.
    aliases: Vec<(DefId, Vec<TyId>)>,
    unions: Vec<OpenUnion>,
}

/// A union of some of [`OpenUnions::aliases`] and other members.
#[derive(Clone)]
struct OpenUnion {
    def: DefId,
    aliases: Vec<DefId>,
    rest: Vec<TyId>,
    /// Made while one of `aliases` was resolved a first time, in vain: other types may hold it.
    stale: bool,
}

impl Ctx<'_> {
    /// The alias's union `d` is being resolved.
    pub(crate) fn open_alias(&mut self, d: DefId) {
        self.open_unions.aliases.push((d, vec![]));
    }

    /// The alias whose union was `before` is resolved again, as `d`: the unions made with `before`
    /// (another alias resolved in between may hold them) get the members of `d`.
    pub(crate) fn reopen_alias(&mut self, before: DefId, d: DefId) {
        self.open_unions.aliases.retain(|(a, _)| *a != before);
        for u in &mut self.open_unions.unions {
            for a in u.aliases.iter_mut().filter(|a| **a == before) {
                *a = d;
                u.stale = true;
            }
        }
    }

    /// The members of alias `a` at `args` (its union is `d`) that are known before its body is
    /// resolved, those written plainly among `members`: `T | string` in its body is `T` when
    /// `string` is one of them.
    pub(crate) fn know_members(
        &mut self,
        a: u32,
        args: &[TyId],
        d: DefId,
        members: &[ast::TypeExpr],
    ) {
        let info = &self.aliases[a as usize];
        let module = info.module;
        let own = info.decl.generics.iter().map(|g| g.name.name.clone());
        let names: Vec<String> = info.outer.iter().cloned().chain(own).collect();
        let plain: Vec<&ast::TypeExpr> = (members.iter())
            .filter(|m| self.plainly_written(m, a, module, 0))
            .collect();
        let mut env = TyEnv::new(module, &names);
        env.args = args.to_vec();
        let expanding = std::mem::replace(&mut self.aliases[a as usize].expanding, true);
        // What is wrong with them is reported when the body is resolved.
        let reported = self.diags.len();
        let mut known = vec![];
        for m in plain {
            let t = self.resolve_type(m, &env);
            let t = self.subst(t, args);
            let t = self.ty.opt_payload(t).unwrap_or(t);
            match self.union_members(t) {
                Some(ms) => known.extend(ms),
                None => known.push(t),
            }
        }
        self.diags.truncate(reported);
        self.aliases[a as usize].expanding = expanding;
        if let Some(open) = (self.open_unions.aliases.iter_mut()).find(|(b, _)| *b == d) {
            open.1 = known;
        }
    }

    /// Does `t`, in the body of alias `a` or of one it names, name no alias but `a` and ones
    /// written plainly themselves, and hold no union? Then it is resolved without resolving `a`.
    fn plainly_written(&self, t: &ast::TypeExpr, a: u32, module: usize, depth: u32) -> bool {
        use ast::TypeExprKind as K;
        let plain = |t: &ast::TypeExpr| self.plainly_written(t, a, module, depth);
        match &t.kind {
            K::Literal(_) => true,
            K::Array(e) => plain(e),
            K::Tuple { elems, .. } => elems.iter().all(plain),
            K::IndexSig { fields, value, .. } => fields.is_empty() && plain(value),
            K::Named { path, args } if path.len() == 1 => {
                let named = match self.lookup_item(module, &path[0].name) {
                    Some(Item::Alias(b)) if b != a => {
                        let b = &self.aliases[b as usize];
                        let of =
                            |t: &ast::TypeExpr| self.plainly_written(t, a, b.module, depth + 1);
                        let free = depth < 4 && !b.expanding && b.decl.generics.is_empty();
                        free && match &b.decl.ty.kind {
                            K::Union(ms) => (ms.iter())
                                .all(|m| matches!(m.kind, K::Null | K::Undefined) || of(m)),
                            _ => of(&b.decl.ty),
                        }
                    }
                    _ => true,
                };
                named && args.iter().all(plain)
            }
            _ => false,
        }
    }

    /// `members` of a union written where `env`'s type parameters have known arguments, beside a
    /// recursive alias that has no members yet: at those arguments (`U<K, V> | K` in the body of
    /// `U<number, string>`), as the union made of them has no type parameters.
    pub(crate) fn known_beside_alias(&mut self, members: &mut [TyId], env: &TyEnv) {
        if env.args.is_empty() || !members.iter().any(|&m| self.opens(m).is_some()) {
            return;
        }
        for m in members {
            *m = self.subst(*m, &env.args);
        }
    }

    /// The alias's union without members yet that `t` is, or `t | null`.
    fn opens(&self, t: TyId) -> Option<DefId> {
        let TyKind::Adt(d, _) = *self.ty.kind(self.ty.opt_payload(t).unwrap_or(t)) else {
            return None;
        };
        (self.open_unions.aliases.iter()).find_map(|(a, _)| (*a == d).then_some(d))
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
            if let Some(d) = self.opens(m).filter(|d| !aliases.contains(d)) {
                aliases.push(d);
            }
        }
        // A type parameter of another alias, which no argument is known for here: the union
        // would keep it.
        if aliases.is_empty() || rest.iter().any(|&t| self.has_type_params(t)) {
            return None;
        }
        for (_, known) in self
            .open_unions
            .aliases
            .iter()
            .filter(|(a, _)| aliases.contains(a))
        {
            rest.retain(|t| !known.contains(t));
        }
        if let ([d], []) = (&aliases[..], &rest[..]) {
            return Some(self.ty.intern(TyKind::Adt(*d, vec![])));
        }
        aliases.sort_by_key(|d| d.0);
        let same = |u: &&OpenUnion| {
            !u.stale
                && u.aliases == aliases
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
        self.open_unions.unions.push(OpenUnion {
            def,
            aliases,
            rest,
            stale: false,
        });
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
}
