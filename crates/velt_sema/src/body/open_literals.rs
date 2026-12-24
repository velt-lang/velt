//! Object literals of type `any` that the program adds properties to (`const o: any = {}; o.a =
//! 1`, #1364). An object literal is an object of a fixed shape, which gets no new properties; one
//! whose own type is `any` has no declared shape to keep, so it is built as a `Record<string,
//! any>` where the program writes a key through `any` that it lacks, or deletes one that it has.
//!
//! Which keys are written is asked of the whole program, not of where the literal goes: a write
//! through a parameter, a field or an element counts as one through the variable. A record costs
//! more than an object, so a literal that has every key the program writes stays one. The keys are
//! known once every body is checked: the literals are then built again in another round
//! ([`grown`], `crate::rounds`).
//!
//! A record given a declared object type is a view of it (`crate::record_cast_views`), also where
//! nothing casts it (`Views::implicit`). A literal stays an object where that would not do:
//! - it may reach a type a record is copied at or refused by (`Ctx::closed_at`), by the names of
//!   that type's fields;
//! - it may reach one a record is a view at, and no variable it is given to is changed through
//!   (`Ctx::directly_changed`): not every operation works on a view;
//! - the program doesn't compile with records (`Keys::off`).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast;

use super::FnCx;
use crate::any::Dynamic;
use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir;
use crate::hir::{Callee, Def, DefId, ExprKind as E, Intrinsic, LocalId, TyId, TyKind};
use crate::visit_ref::{self as visit, Visit};

/// The keys the program's code writes and deletes through `any`.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Keys {
    written: FxHashSet<String>,
    deleted: FxHashSet<String>,
    /// A key known only at run time is written, or deleted: it may be any.
    computed: bool,
    /// A number is.
    number: bool,
    /// The fields of the object types a record must not reach (`Ctx::closed_at`).
    closed: Vec<Vec<String>>,
    /// Those of the types a record may reach as a view.
    viewed: Vec<Vec<String>>,
    /// The keys of the literals a variable is given and then changed through, by a key the literal
    /// lacks or a delete.
    direct: Vec<Vec<String>>,
    /// The program has literals that are records.
    made: bool,
    /// It has none, whatever keys it writes: it doesn't compile with one.
    off: bool,
}

/// This round's state (module docs).
#[derive(Clone, Default)]
pub(crate) struct OpenLiterals {
    /// The keys the rounds before found.
    keys: Keys,
    /// Those this round finds.
    found: Keys,
    /// The keys of the literals this round built as objects; `None`: not known.
    shut: Vec<Option<Vec<String>>>,
    /// The keys of those it built as records.
    opened: Vec<Option<Vec<String>>>,
    /// The literals, by their spans, with their keys.
    all: Vec<(Span, Vec<String>)>,
    /// The types the program converts dynamic values to.
    converted: Vec<TyId>,
}

crate::units::codec::structs! {
    Keys { written, deleted, computed, number, closed, viewed, direct, made, off, }
    OpenLiterals { keys, found, shut, opened, all, converted, }
}

impl Keys {
    /// Is a literal with the keys `own` to be a record?
    fn open(&self, own: Option<&[String]>) -> bool {
        if self.off {
            return false;
        }
        let may_have = |f: &String| {
            self.computed || self.written.contains(f) || own.is_none_or(|own| own.contains(f))
        };
        let reaches = |types: &[Vec<String>]| types.iter().any(|t| t.iter().all(may_have));
        // Not every operation works on a view: made only where the literal itself is changed.
        let direct = own.is_some_and(|own| self.direct.iter().any(|d| d == own));
        if reaches(&self.closed) || !direct && reaches(&self.viewed) {
            return false;
        }
        let Some(own) = own else {
            let named = !(self.written.is_empty() && self.deleted.is_empty());
            return self.computed || self.number || named;
        };
        self.computed
            || self.number && own.iter().all(|k| k.bytes().all(|b| b.is_ascii_digit()))
            || self.written.iter().any(|k| !own.contains(k))
            || self.deleted.iter().any(|k| own.contains(k))
    }

    fn add(&mut self, other: Keys) {
        self.written.extend(other.written);
        self.deleted.extend(other.deleted);
        self.computed |= other.computed;
        self.number |= other.number;
    }
}

/// The names of the fields an object of these always has.
fn required(fields: Vec<(String, TyId, bool)>) -> Vec<String> {
    (fields.into_iter()).filter(|f| !f.2).map(|f| f.0).collect()
}

#[derive(PartialEq, Eq, Hash)]
enum Var {
    Local(DefId, LocalId),
    Global(DefId),
}

/// The variables literals are given to, and the keys changed through variables.
struct Changed<'a> {
    all: &'a [(Span, Vec<String>)],
    /// The function being read.
    f: DefId,
    held: FxHashMap<Var, Vec<String>>,
    /// The variable, the key (`None`: known only at run time) and whether it is deleted.
    changed: Vec<(Var, Option<String>, bool)>,
}

impl Changed<'_> {
    /// The keys of the literal `init` is.
    fn literal(&self, init: &hir::Expr) -> Option<Vec<String>> {
        let l = self.all.iter().find(|l| l.0 == init.span)?;
        Some(l.1.clone())
    }

    fn var(&self, e: &hir::Expr) -> Option<Var> {
        match &e.kind {
            E::Local(l, _) => Some(Var::Local(self.f, *l)),
            E::Global(d) => Some(Var::Global(*d)),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } => self.var(args.first()?),
            _ => None,
        }
    }
}

impl Visit for Changed<'_> {
    fn stmt(&mut self, s: &hir::Stmt) {
        if let hir::StmtKind::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            if let Some(keys) = self.literal(init) {
                self.held.insert(Var::Local(self.f, *local), keys);
            }
        }
    }

    fn expr(&mut self, e: &hir::Expr) {
        let E::Call {
            callee: Callee::Intrinsic(i),
            args,
        } = &e.kind
        else {
            return;
        };
        let delete = matches!(i, Intrinsic::AnyDelete);
        if !delete && !matches!(i, Intrinsic::AnySet | Intrinsic::AnySetIndex) {
            return;
        }
        let [o, k, ..] = args.as_slice() else {
            return;
        };
        let key = match &k.kind {
            E::Lit(hir::Lit::Str(s)) => Some(s.clone()),
            _ => None,
        };
        if let Some(v) = self.var(o) {
            self.changed.push((v, key, delete));
        }
    }
}

/// What becomes of a key of an object an `any` holds.
pub(crate) enum Change<'a> {
    Write(&'a str),
    Delete(&'a str),
    /// A number.
    Number,
}

impl Ctx<'_> {
    /// The program's code changes a key through `any`.
    pub(crate) fn note_open_change(&mut self, change: Change) {
        let found = &mut self.objects.open_literals.found;
        match change {
            Change::Write("") | Change::Delete("") => found.computed = true,
            Change::Number => found.number = true,
            Change::Write(k) => {
                if !found.written.contains(k) {
                    found.written.insert(k.to_string());
                }
            }
            Change::Delete(k) => {
                if !found.deleted.contains(k) {
                    found.deleted.insert(k.to_string());
                }
            }
        }
    }
}

impl Ctx<'_> {
    /// Does the program have object literals of type `any` that are records, or are to be?
    pub(crate) fn open_literals_wanted(&self) -> bool {
        let state = &self.objects.open_literals;
        !state.opened.is_empty() || {
            let mut keys = state.keys.clone();
            keys.add(state.found.clone());
            state.shut.iter().any(|own| keys.open(own.as_deref()))
        }
    }

    /// Did a round before find that it has literals that are records?
    pub(crate) fn open_literals_made(&self) -> bool {
        self.objects.open_literals.keys.made
    }

    /// The pairs of the type of a literal that is a record and the object types the program
    /// converts dynamic values to without a cast (`Views::implicit`).
    pub(crate) fn open_literal_pairs(&mut self) -> Vec<(TyId, TyId)> {
        let Some(record) = self.open_literal_type() else {
            return vec![];
        };
        let mut to = self.object_impls.views.implicit.clone();
        let aliased = self.open_literal_aliased();
        to.retain(|&t| aliased || self.record_copy_told(t));
        to.into_iter().map(|t| (record, t)).collect()
    }

    /// May the program write to such a record through one it got from an `any`?
    fn open_literal_aliased(&self) -> bool {
        let to = &self.objects.open_literals.converted;
        self.object_impls.views.record_written
            && to.iter().any(|&t| self.record_type_args(t).is_some())
    }

    /// The type of the literals that are records, which an `any` holds then.
    pub(crate) fn open_literal_type(&mut self) -> Option<TyId> {
        if !self.open_literals_wanted() {
            return None;
        }
        let (record, any) = (self.prelude_adt("Record")?, self.any_type()?);
        let str_ = self.ty.str_;
        Some(self.ty.intern(TyKind::Adt(record, vec![str_, any])))
    }

    /// The types the program converts dynamic values to where a literal that is a record would be
    /// copied and the program could tell, or would be refused: the names of the fields such a
    /// value has. A view of the record is no copy (`crate::record_cast_views`).
    ///
    /// And those of the types it would be a view at.
    fn closed_at(&mut self) -> (Vec<Vec<String>>, Vec<Vec<String>>) {
        let Some(record) = self.open_literal_type() else {
            return Default::default();
        };
        let mut top = self.objects.open_literals.converted.clone();
        top.extend(self.instantiated_view_targets());
        let aliased = self.open_literal_aliased();
        // Whether the conversion is one lowering makes views at (`Views::casts`).
        let mut work: Vec<(TyId, bool)> = top.into_iter().map(|t| (t, true)).collect();
        let held = crate::any_iface_sites::held_types(self);
        let params = held.into_iter().flat_map(|t| self.params_called_with(t));
        work.extend(params.collect::<Vec<_>>().into_iter().map(|t| (t, false)));
        let (mut seen, mut out, mut views) = (FxHashSet::default(), vec![], vec![]);
        while let Some((t, site)) = work.pop() {
            let t = self.ty.opt_payload(t).unwrap_or(t);
            if !seen.insert((t, site)) || self.dynamic(t).is_some() || self.has_type_params(t) {
                continue;
            }
            if self.view_object(t) {
                let viewed = site && self.object_impls.views.accepted.contains(&(record, t));
                let fields = self.view_fields(t).unwrap_or_default();
                if viewed {
                    views.push(required(fields));
                    continue;
                }
                work.extend(fields.iter().map(|f| (f.1, false)));
                // What the copy's own objects, arrays and maps would take is not followed.
                let parts =
                    !self.declared_by_std(t) && fields.iter().any(|f| !self.plain_field(f.1));
                if aliased || parts || self.record_copy_told(t) {
                    out.push(required(fields));
                }
                continue;
            }
            if let Some(members) = self.union_members(t) {
                // Told apart by the types and the literals of their fields, which a record lacks.
                let objects: Vec<TyId> = (members.iter().copied())
                    .filter(|&m| self.view_object(m))
                    .collect();
                if objects.len() > 1 {
                    for m in objects {
                        out.push(required(self.view_fields(m).unwrap_or_default()));
                    }
                }
                work.extend(members.into_iter().map(|m| (m, site)));
                continue;
            }
            match self.ty.kind(t).clone() {
                TyKind::Array(e) => work.push((e, site)),
                TyKind::Tuple(es) => work.extend(es.into_iter().map(|e| (e, site))),
                TyKind::Promise(v, _) | TyKind::FnPtr { ret: v, .. } => work.push((v, false)),
                // An interface with methods takes no record.
                TyKind::Dyn(d, _) => out.extend(self.iface(d).map(|i| {
                    let methods = (i.methods.iter())
                        .filter(|m| !m.name.starts_with("set "))
                        .map(|m| m.name.clone());
                    let fields = i.fields.iter().filter(|f| !f.optional);
                    methods.chain(fields.map(|f| f.name.clone())).collect()
                })),
                _ => {
                    if let Some((_, v)) = self.record_type_args(t) {
                        work.push((v, site));
                    }
                }
            }
        }
        (out, views)
    }

    /// The keys of the literals a variable is given and then changed through (`Keys::direct`).
    fn directly_changed(&self) -> Vec<Vec<String>> {
        let mut found = Changed {
            all: &self.objects.open_literals.all,
            f: DefId(0),
            held: FxHashMap::default(),
            changed: vec![],
        };
        for (i, d) in self.defs.iter().enumerate() {
            if std_def(self, DefId(i as u32)) {
                continue;
            }
            let init = match (d, &self.info[i]) {
                (Some(Def::Global(g)), _) => Some(&g.init),
                (_, DefInfo::Global(g)) => g.init.as_ref(),
                _ => None,
            };
            if let Some(init) = init {
                if let Some(keys) = found.literal(init) {
                    found.held.insert(Var::Global(DefId(i as u32)), keys);
                }
                visit::expr(init, &mut found);
            }
            if let Some(Def::Fn(f)) = d {
                found.f = DefId(i as u32);
                visit::block(&f.body.block, &mut found);
            }
        }
        let Changed { held, changed, .. } = found;
        let of = |(v, key, delete): (Var, Option<String>, bool)| {
            let own = held.get(&v)?;
            let new = key.is_none_or(|k| own.contains(&k) == delete);
            new.then(|| own.clone())
        };
        changed.into_iter().filter_map(of).collect()
    }

    /// Could the program tell a copy of an object at type `t` from the object? std only reads
    /// what it is given.
    fn record_copy_told(&mut self, t: TyId) -> bool {
        let views = &self.object_impls.views;
        if views.looked.contains(&t) {
            return true;
        }
        let std = self.declared_by_std(t);
        let writes: Vec<_> = (views.writes.iter())
            .filter(|w| !std || w.0.is_some())
            .map(|(at, name, _)| (*at, name.clone()))
            .collect();
        !std && self.runs_own_code(t) || self.holds_written(t, &writes)
    }

    /// The types of the parameters of the functions a value of type `t` held in an `any` is, or has
    /// as methods: a call through the `any` converts its arguments to them.
    fn params_called_with(&self, t: TyId) -> Vec<TyId> {
        let t = self.ty.opt_payload(t).unwrap_or(t);
        match self.ty.kind(t) {
            TyKind::FnPtr { params, .. } => params.clone(),
            TyKind::Adt(d, _) if !self.is_object_type(t) => match self.adt(*d) {
                Some(a) if !self.modules[a.module].is_std => (a.methods.values())
                    .flat_map(|m| self.fn_info(m.def).params.iter().map(|p| p.ty))
                    .collect(),
                _ => vec![],
            },
            TyKind::Adt(d, _) => (self.adt(*d).into_iter())
                .flat_map(|a| a.fields.iter())
                .filter_map(|f| match self.ty.kind(f.ty) {
                    TyKind::FnPtr { params, .. } => Some(params.clone()),
                    _ => None,
                })
                .flatten()
                .collect(),
            _ => vec![],
        }
    }
}

/// Did this round build a literal as an object that the keys it found ask to be a record? The
/// program is then checked again with them. A literal that may be converted to an object type at
/// which a record would be a copy stays an object (`Ctx::closed_at`): known once a round had the
/// records, whose conversions are views. A program with errors is checked without records.
pub(crate) fn grown(cx: &mut Ctx, assumed: &mut Keys, errors: bool) -> bool {
    if errors {
        let made = std::mem::take(&mut assumed.made);
        assumed.off |= made;
        return made;
    }
    if !cx.copies_checked || !cx.open_literals_wanted() {
        return false;
    }
    let (closed, viewed) = match assumed.made {
        true => cx.closed_at(),
        false => Default::default(),
    };
    let direct = cx.directly_changed();
    let state = &cx.objects.open_literals;
    let mut keys = state.keys.clone();
    keys.add(state.found.clone());
    for (known, new) in [
        (&mut keys.closed, closed),
        (&mut keys.viewed, viewed),
        (&mut keys.direct, direct),
    ] {
        known.extend(new);
        known.sort_unstable();
        known.dedup();
    }
    let mut all = state.shut.iter().chain(&state.opened);
    keys.made = all.any(|own| keys.open(own.as_deref()));
    // One that is a record already may have to be an object after all.
    let changed = state.shut.iter().any(|own| keys.open(own.as_deref()))
        || state.opened.iter().any(|own| !keys.open(own.as_deref()));
    if changed {
        *assumed = keys;
    }
    changed
}

/// Start a round with the keys the rounds before found.
pub(crate) fn assume(cx: &mut Ctx, keys: &Keys) {
    cx.objects.open_literals.keys = keys.clone();
}

impl FnCx<'_, '_> {
    /// A dynamic value is converted to `t`.
    pub(super) fn note_open_target(&mut self, t: TyId) {
        let converted = &mut self.cx.objects.open_literals.converted;
        if !converted.contains(&t) && !self.cx.scopes[self.module].is_std {
            converted.push(t);
        }
    }

    /// The object literal `props`, without methods or accessors, where an `any` is expected: a
    /// record when the program gives it keys it lacks (module docs). `None`: an object.
    pub(super) fn open_literal(
        &mut self,
        props: &[ast::ObjectProp],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let any = self.hint(exp)?;
        if self.cx.dynamic(any) != Some(Dynamic::Any) || self.cx.scopes[self.module].is_std {
            return None;
        }
        // What converts, prints or awaits an object calls a method of these names: not a record's.
        let called = |k: &str| {
            crate::js_protos::OBJECT_PROTO.contains(&k)
                || matches!(k, "toJSON" | "then")
                || k.starts_with("[Symbol")
        };
        let fixed = |p: &ast::ObjectProp| match p {
            ast::ObjectProp::Method(_) => true,
            ast::ObjectProp::KeyValue(k, _) | ast::ObjectProp::Shorthand(k) => called(&k.name),
            ast::ObjectProp::Spread(_) => false,
        };
        if props.iter().any(fixed) {
            return None;
        }
        let name = |p: &ast::ObjectProp| match p {
            ast::ObjectProp::KeyValue(k, _) | ast::ObjectProp::Shorthand(k) => Some(k.name.clone()),
            _ => None,
        };
        let own: Option<Vec<String>> = props.iter().map(name).collect();
        let state = &mut self.cx.objects.open_literals;
        if let Some(own) = &own {
            state.all.push((span, own.clone()));
        }
        if !state.keys.open(own.as_deref()) {
            if !state.shut.contains(&own) {
                state.shut.push(own);
            }
            return None;
        }
        let record = self.cx.prelude_adt("Record")?;
        if self.proto_key(props) {
            return Some(self.error_expr(span));
        }
        self.cx.objects.open_literals.opened.push(own);
        let str_ = self.cx.ty.str_;
        Some(self.record_literal(record, str_, any, props, span))
    }
}
