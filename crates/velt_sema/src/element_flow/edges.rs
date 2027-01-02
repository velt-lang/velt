//! The edges of [`super::Flow`]: a walk of the program's own bodies.

use crate::units::asked::Question;
use std::cell::{OnceCell, RefCell};

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::FileId;

use super::runs::{arguments, peel, Run, Table};
use super::{shape, Flow, Place};
use crate::body::lazy_std::record_args;
use crate::copy_flow::keeps_nothing;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::fresh_returns::slot_methods;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Pat, PatKind, Stmt,
    StmtKind as S, TyId, TyKind,
};
use crate::visit_ref::{self as visit, Visit};

pub(super) struct Edges<'a, 'm> {
    pub cx: &'a Ctx<'m>,
    std: &'a FxHashSet<FileId>,
    /// The fields' names of the object types an element may have ([`super::element_shapes`]).
    shapes: FxHashSet<Vec<String>>,
    /// The object types converted to that hold arrays of such types ([`super::rows_targets`]).
    with_rows: Vec<TyId>,
    /// The run walked.
    pub f: Run,
    /// The program's own functions.
    pub fns: FxHashMap<DefId, &'a FnDef>,
    /// The program's methods by name in definition order. Only calls through
    /// interfaces need this index. The function set is fixed for this flow.
    methods_by_name: OnceCell<FxHashMap<&'a str, Vec<DefId>>>,
    pub runs: Table,
    /// The function values whose calls are followed: given to std or to a run of its own, called
    /// where they stand, or held by a `const`.
    followed: FxHashSet<*const Expr>,
    /// The object types asked about ([`super::held_written`]), and which of them a value of a type
    /// holds.
    held: &'a [DefId],
    /// Only what a dynamic value may be is asked ([`super::added_keys`]).
    origins: bool,
    holding: RefCell<FxHashMap<TyId, Vec<u32>>>,
    names: RefCell<FxHashMap<String, u32>>,
    carries: RefCell<FxHashMap<TyId, bool>>,
    flow: Flow,
}

/// The flow of the program (module docs); `std`: the files of std; `held`: the object types whose
/// objects made dynamic have a place ([`Place::Held`]).
pub(super) fn flow(
    cx: &Ctx,
    std: &FxHashSet<FileId>,
    (shapes, with_rows): (FxHashSet<Vec<String>>, Vec<TyId>),
    held: &[DefId],
    origins: bool,
) -> Flow {
    let own: Vec<DefId> = cx.defs_outside_std_unit(Question::Pass).collect();
    let fns: FxHashMap<DefId, &FnDef> = (own.iter())
        .filter_map(|&d| match cx.defs.get(d.0 as usize)? {
            Some(Def::Fn(f)) if !std.contains(&f.span.file) => Some((d, f)),
            _ => None,
        })
        .collect();
    let mut edges = Edges {
        cx,
        std,
        shapes,
        with_rows,
        f: (DefId(0), 0),
        fns,
        methods_by_name: OnceCell::new(),
        runs: Table::default(),
        followed: FxHashSet::default(),
        held,
        origins,
        holding: RefCell::default(),
        names: RefCell::default(),
        carries: RefCell::default(),
        flow: Flow::default(),
    };
    for d in own {
        edges.f = (d, 0);
        match &cx.info[d.0 as usize] {
            DefInfo::Global(g) => {
                if let Some(e) = g.init.as_ref().filter(|e| !std.contains(&e.span.file)) {
                    visit::expr(e, &mut edges);
                    edges.flow(e, Place::Global(d));
                }
            }
            DefInfo::Adt(a) if !std.contains(&a.span.file) => {
                for (at, f) in a.fields.iter().enumerate() {
                    if edges.converted_in_glue(f.ty) {
                        if let Some(p) = edges.field(d, at) {
                            edges.flow.link(Place::Converted, p);
                        }
                    }
                    if let Some(e) = &f.default {
                        visit::expr(e, &mut edges);
                        if let Some(p) = edges.field(d, at) {
                            edges.flow(e, p);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // The closures are walked where they are made.
    let mut closures: FxHashSet<DefId> = FxHashSet::default();
    for f in edges.fns.values() {
        visit::exprs(&f.body.block, &mut |e: &Expr| {
            if let E::Closure(c) = e.kind {
                closures.insert(c);
            }
        });
    }
    let mut named: Vec<DefId> = (edges.fns.keys().copied())
        .filter(|d| !closures.contains(d))
        .collect();
    named.sort_unstable();
    for d in named {
        edges.runs.borrow_mut().queue((d, 0));
    }
    loop {
        let Some(r) = edges.runs.borrow_mut().next() else {
            return edges.flow;
        };
        let Some(&f) = edges.fns.get(&r.0) else {
            continue;
        };
        edges.f = r;
        edges.taken(f);
        visit::block(&f.body.block, &mut edges);
        if let Some(v) = &f.body.block.value {
            edges.flow(v, Place::Ret(r));
        }
    }
}

impl<'a> Edges<'a, '_> {
    /// Can a value of type `t` be an element, or hold one as a container does, which an object of a
    /// generic class is (`Repo<Row>`)? Another class's object or one of another shape holds it in a
    /// field, which has a place of its own.
    pub(super) fn carries(&self, t: TyId) -> bool {
        if let Some(&known) = self.carries.borrow().get(&t) {
            return known;
        }
        // A type met again within itself adds nothing.
        self.carries.borrow_mut().insert(t, false);
        let out = match self.cx.ty.kind(t) {
            TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) | TyKind::Ptr(x) => {
                self.carries(*x)
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                self.carries(*a) || self.carries(*b)
            }
            TyKind::Tuple(xs) => xs.iter().any(|&x| self.carries(x)),
            TyKind::Dyn(..) | TyKind::Param(_) | TyKind::Op(..) => true,
            TyKind::Adt(d, args) => {
                // A proxy holds its target.
                args.iter().any(|&x| self.carries(x))
                    || Some(*d) == self.cx.prelude_adt("Proxy")
                    || shape(self.cx, t).is_some_and(|s| self.shapes.contains(&s))
                    || (self.cx.adt(*d).and_then(|a| a.base)).is_some_and(|b| self.carries(b))
                    || (self.cx.enum_info(*d)).is_some_and(|e| {
                        (e.variants.iter()).any(|v| v.payload.iter().any(|&p| self.carries(p)))
                    })
            }
            _ => false,
        };
        self.carries.borrow_mut().insert(t, out);
        out
    }

    /// The types of `held` a value of type `t` may be or hold, or give where it or a method of it is
    /// called.
    fn holds(&self, t: TyId) -> Vec<u32> {
        if self.held.is_empty() {
            return vec![];
        }
        if let Some(known) = self.holding.borrow().get(&t) {
            return known.clone();
        }
        let (mut seen, mut work) = (FxHashSet::default(), vec![t]);
        let mut out = vec![];
        while let Some(t) = work.pop() {
            if !seen.insert(t) {
                continue;
            }
            let kind = self.cx.ty.kind(t);
            work.extend(crate::types::contents(kind));
            if let TyKind::Closure(f) = kind {
                work.extend(self.fns.get(f).map(|f| f.ret));
            }
            if let TyKind::Adt(d, _) = kind {
                out.extend(self.held.iter().position(|h| h == d).map(|k| k as u32));
                let fields = self.cx.adt(*d).into_iter().flat_map(|a| &a.fields);
                work.extend(fields.map(|f| f.ty));
                let methods = self.cx.adt(*d).into_iter().flat_map(|a| a.methods.values());
                work.extend(methods.filter_map(|m| Some(self.fns.get(&m.def)?.ret)));
                let variants = self.cx.enum_info(*d).into_iter().flat_map(|e| &e.variants);
                work.extend(variants.flat_map(|v| v.payload.iter().copied()));
            }
        }
        self.holding.borrow_mut().insert(t, out.clone());
        out
    }

    /// The place of field `at` of `d`. `None` for a tuple's part, and for a field whose type has a
    /// type parameter in it (`items: T[]`): the object is a container, and holds it itself.
    fn field(&self, mut d: DefId, at: usize) -> Option<Place> {
        let f = self.cx.adt(d)?.fields.get(at)?;
        let class = self.cx.adt(d)?.kind == crate::hir::AdtKind::Class;
        let mut generic = self.cx.has_type_params(f.ty);
        while let Some(TyKind::Adt(b, _)) = (self.cx.adt(d)?.base).map(|b| self.cx.ty.kind(b)) {
            d = *b;
            let inherited = self.cx.adt(d)?.fields.iter().find(|x| x.name == f.name);
            generic |= inherited.is_some_and(|x| self.cx.has_type_params(x.ty));
        }
        let place = Place::Field(class.then_some(d), self.name(&f.name));
        (!generic).then_some(place)
    }

    fn name(&self, name: &str) -> u32 {
        let mut names = self.names.borrow_mut();
        let next = names.len() as u32;
        *names.entry(name.to_string()).or_insert(next)
    }

    /// The type `t` is out of its options and shares.
    pub(super) fn core(&self, mut t: TyId) -> TyId {
        while let TyKind::Option(x, _) | TyKind::Shared(x) = self.cx.ty.kind(t) {
            t = *x;
        }
        t
    }

    fn of(&self, e: &Expr) -> Vec<Place> {
        let mut out = vec![];
        self.sources(e, &mut out);
        out
    }

    /// Where the value of `e`, or what it holds, may come from.
    fn sources(&self, e: &Expr, out: &mut Vec<Place>) {
        if self.origins {
            return self.origin(e, out);
        }
        if !self.carries(e.ty) {
            return;
        }
        let mut add = |p: Place| {
            if !out.contains(&p) {
                out.push(p);
            }
        };
        match &e.kind {
            E::Local(l, _) => add(Place::Local(self.f, *l)),
            E::Global(d) => add(Place::Global(*d)),
            E::Field { base, index, .. } => {
                let place = match *self.cx.ty.kind(self.core(base.ty)) {
                    TyKind::Adt(d, _) => self.field(d, *index as usize),
                    _ => None,
                };
                place.into_iter().for_each(add);
                // A class's object holds in its other fields what has their places.
                if !matches!(place, Some(Place::Field(Some(_), _))) {
                    self.sources(base, out);
                }
            }
            E::Index { base, .. } => self.sources(base, out),
            E::Call { callee, args } => self.result(callee, args, e, out),
            E::If { then, els, .. } => {
                self.sources(then, out);
                self.sources(els, out);
            }
            E::Logical { lhs, rhs, .. } => {
                self.sources(lhs, out);
                self.sources(rhs, out);
            }
            E::Block(b) => b.value.iter().for_each(|v| self.sources(v, out)),
            E::Match { arms, .. } => arms.iter().for_each(|a| self.sources(&a.body, out)),
            E::Variant { args: xs, .. } | E::ArrayLit(xs) | E::Tuple(xs) => {
                xs.iter().for_each(|x| self.sources(x, out))
            }
            E::New { def, args, .. } => match self.cx.adt(*def) {
                Some(a) if self.std.contains(&a.span.file) => self.given(args, out),
                Some(a) => {
                    // The new object is the constructor's first parameter.
                    if let Some(c) = a.ctor.filter(|c| self.fns.contains_key(c)) {
                        let run = self.called(e, c, args);
                        let this = self.fns[&c].params.first().map(|p| p.local);
                        this.into_iter().for_each(|l| add(Place::Local(run, l)));
                    }
                }
                None => {}
            },
            E::AdtLit { def, fields, .. } => {
                for (at, x) in fields.iter().enumerate() {
                    if self.field(*def, at).is_none() {
                        self.sources(x, out);
                    }
                }
            }
            E::Assign { value: x, .. }
            | E::Cast(x)
            | E::Await(x)
            | E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::UnwrapVariant { expr: x, .. }
            | E::Upcast(x)
            | E::Downcast(x) => self.sources(x, out),
            E::ToDyn { expr: x, .. } => {
                for k in self.holds(x.ty) {
                    add(Place::Held(k));
                }
                self.sources(x, out)
            }
            _ => {}
        }
    }

    /// Where the result of a call may come from.
    fn result(&self, callee: &Callee, args: &[Expr], e: &Expr, out: &mut Vec<Place>) {
        match callee {
            Callee::Def(d, _) if self.fns.contains_key(d) => {
                out.push(Place::Ret(self.called(e, *d, args)))
            }
            Callee::Def(..) => self.given(args, out),
            Callee::Intrinsic(Intrinsic::Clone) => {}
            Callee::Intrinsic(i) => {
                match i {
                    Intrinsic::AnyTo | Intrinsic::AnyToExact
                        if self.container(e.ty)
                            || self.may_be_container(e.ty)
                            || self.element_cast(args)
                            || self.with_rows.contains(&self.core(e.ty)) =>
                    {
                        out.push(Place::Converted)
                    }
                    // An object an `any` holds, whatever fields it has.
                    Intrinsic::AnyGet | Intrinsic::AnyIndex | Intrinsic::AnyCall => {
                        out.push(Place::Heap)
                    }
                    _ => {}
                }
                args.iter().for_each(|a| self.sources(a, out));
            }
            Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                let methods = self.methods(callee, args);
                out.extend(methods.into_iter().map(|m| Place::Ret((m, 0))));
                if let Some(p) = self.slot_field(callee, args) {
                    out.push(p);
                }
                out.push(Place::Heap);
                self.given(args, out);
            }
            Callee::Indirect(f) => match self.function(f) {
                Some(d) => out.push(Place::Ret(d)),
                None => out.push(Place::Heap),
            },
        }
    }

    /// What a call of std with `args` may give back or pass on: what they hold, and what the
    /// functions among them return.
    fn given(&self, args: &[Expr], out: &mut Vec<Place>) {
        for a in args {
            match self.function(a) {
                Some(d) => out.push(Place::Ret(d)),
                None => self.sources(a, out),
            }
        }
    }

    /// The program's methods a call through a class's table or an interface may run.
    fn methods(&self, callee: &Callee, args: &[Expr]) -> Vec<DefId> {
        match callee {
            Callee::Virtual { slot } => match args.first().map(|a| self.core(a.ty)) {
                Some(t) => match *self.cx.ty.kind(t) {
                    TyKind::Adt(d, _) => slot_methods(self.cx, d, *slot),
                    _ => vec![],
                },
                None => vec![],
            },
            Callee::Dyn { slot, .. } | Callee::ParamMethod { slot, .. } => {
                let Some(m) = (self.interface(callee, args))
                    .and_then(|i| self.cx.iface(i)?.methods.get(*slot as usize))
                else {
                    return vec![];
                };
                let by_name = self.methods_by_name.get_or_init(|| {
                    let mut methods: FxHashMap<&str, Vec<DefId>> = FxHashMap::default();
                    let mut scanned = 0;
                    for d in self.cx.defs_outside_std_unit(Question::Pass) {
                        scanned += 1;
                        if let DefInfo::Adt(a) = &self.cx.info[d.0 as usize] {
                            for (name, method) in &a.methods {
                                if self.fns.contains_key(&method.def) {
                                    methods.entry(name).or_default().push(method.def);
                                }
                            }
                        }
                    }
                    super::count(scanned);
                    methods
                });
                by_name.get(m.name.as_str()).cloned().unwrap_or_default()
            }
            _ => vec![],
        }
    }

    fn interface(&self, callee: &Callee, args: &[Expr]) -> Option<DefId> {
        match callee {
            Callee::ParamMethod { iface, .. } => Some(*iface),
            _ => match *self.cx.ty.kind(self.core(args.first()?.ty)) {
                TyKind::Dyn(i, _) => Some(i),
                _ => None,
            },
        }
    }

    /// The field an interface's slot reads or writes, of the object types that implement it.
    fn slot_field(&self, callee: &Callee, args: &[Expr]) -> Option<Place> {
        let (Callee::Dyn { slot, .. } | Callee::ParamMethod { slot, .. }) = callee else {
            return None;
        };
        let i = self.cx.iface(self.interface(callee, args)?)?;
        let at = (*slot as usize).checked_sub(i.methods.len())?;
        let f = i.fields.get(at % i.fields.len().max(1))?;
        Some(Place::Field(None, self.name(&f.name)))
    }

    /// Is a conversion of `args` one of an element (`Views::element_casts`)?
    fn element_cast(&self, args: &[Expr]) -> bool {
        let casts = &self.cx.object_impls.views.element_casts;
        (args.first()).is_some_and(|a| casts.contains(&a.span))
    }

    /// The parameters of `f` that a call through `any` may give what it converts.
    fn taken(&mut self, f: &FnDef) {
        for p in &f.params {
            let to = Place::Local(self.f, p.local);
            if self.converted_in_glue(p.ty) {
                self.flow.link(Place::Converted, to);
            }
            if self.origins {
                self.flow.params.insert(to);
                // A method's may be given one by a call the flow doesn't have.
                if f.self_ty.is_some() && self.cx.fn_sites.any_calls {
                    self.flow.link(Place::Heap, to);
                }
            }
        }
    }

    /// Does a call or a write through `any` convert values to `t`, which may hold elements?
    fn converted_in_glue(&self, t: TyId) -> bool {
        let t = self.core(t);
        let rows = self.container(t) || self.with_rows.contains(&t);
        rows && self.cx.any_arguments.contains(&t)
    }

    /// Is `t` an array, a tuple or a record, or an optional one?
    fn container(&self, t: TyId) -> bool {
        let t = self.core(t);
        matches!(self.cx.ty.kind(t), TyKind::Array(_) | TyKind::Tuple(_))
            || record_args(self.cx, t).is_some()
    }

    /// Is `t` a type parameter, or made of one: a list where the function is called for one
    /// (`cast<Row[]>`)?
    fn may_be_container(&self, t: TyId) -> bool {
        matches!(
            self.cx.ty.kind(self.core(t)),
            TyKind::Param(_) | TyKind::Op(..)
        )
    }

    fn flow(&mut self, from: &Expr, to: Place) {
        for p in self.of(from) {
            self.flow.link(p, to);
        }
    }

    /// `values` are stored into the container `into`.
    fn store(&mut self, values: Vec<Place>, into: &Expr) {
        let of = self.of(into);
        if !values.is_empty() && !of.is_empty() {
            self.flow.stores.push((values, of));
        }
    }

    /// `values`, which may be elements, are written into elements of the array `into`.
    fn moved(&mut self, values: &[Place], into: &Expr) {
        let TyKind::Array(t) = *self.cx.ty.kind(self.core(into.ty)) else {
            return;
        };
        let of = self.of(into);
        if !values.is_empty() && !of.is_empty() {
            self.flow.moved.push((self.core(t), values.to_vec(), of));
        }
    }

    /// Does the method `d` of std's arrays move elements within its array?
    fn reorders(&self, d: DefId) -> bool {
        const CUT: &str = velt_common::std_key!(array_cut);
        const NAMES: [&str; 4] = ["reverse", "splice", "copyWithin", CUT];
        let Some(Some(Def::Fn(f))) = self.cx.defs.get(d.0 as usize) else {
            return false;
        };
        let name = f.name.rsplit(['.', ':']).next().unwrap_or(&f.name);
        NAMES.contains(&name)
    }

    /// Run `r` is given `args`, its receiver first where it has one.
    fn call(&mut self, r: Run, args: &[Expr]) {
        let Some(&f) = self.fns.get(&r.0) else {
            return;
        };
        for (a, l) in arguments(f, args) {
            self.flow(a, Place::Local(r, l));
            // The run has the function by name.
            if r.1 > 0 && self.function(a).is_some() {
                self.followed.insert(peel(a));
            }
        }
    }

    /// A call of std, or `new` of one of its classes: what it is given goes to the functions
    /// among `args`, and into the receiver of a method (`xs.push(row)`, `map.set(k, row)`).
    fn call_std(&mut self, args: &[Expr], method: bool) {
        let mut all = vec![];
        self.given(args, &mut all);
        for a in args {
            match self.function(a) {
                Some(r) => {
                    self.followed.insert(peel(a));
                    for p in self.fns.get(&r.0).into_iter().flat_map(|f| &f.params) {
                        for &from in &all {
                            self.flow.link(from, Place::Local(r, p.local));
                        }
                    }
                }
                None if matches!(self.cx.ty.kind(self.core(a.ty)), TyKind::FnPtr { .. }) => {
                    all.iter().for_each(|&p| self.flow.link(p, Place::Heap));
                }
                None => {}
            }
        }
        if let (true, Some((first, rest))) = (method, args.split_first()) {
            let mut values = vec![];
            self.given(rest, &mut values);
            self.moved(&values, first);
            self.store(values, first);
        }
    }

    /// Run `r` may be called where the flow can't follow, through a value.
    fn called_anywhere(&mut self, r: Run) {
        self.flow.link(Place::Ret(r), Place::Heap);
        for p in self.fns.get(&r.0).into_iter().flat_map(|f| &f.params) {
            self.flow.link(Place::Heap, Place::Local(r, p.local));
        }
    }

    /// Pattern `p` is given a value from `from`.
    fn bind(&mut self, p: &Pat, from: &[Place]) {
        let f = self.f;
        // A part is no value the origin of the whole tells of.
        let from = match self.origins {
            true => &[Place::Heap],
            false => from,
        };
        let to = |s: &mut Self, l: LocalId| {
            (from.iter()).for_each(|&p| s.flow.link(p, Place::Local(f, l)))
        };
        match &p.kind {
            PatKind::Binding(l, _) => to(self, *l),
            PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
                ps.iter().for_each(|p| self.bind(p, from))
            }
            PatKind::Array { elems, rest } => {
                elems.iter().for_each(|p| self.bind(p, from));
                rest.iter().for_each(|l| to(self, *l));
            }
            PatKind::Some(p) => self.bind(p, from),
            PatKind::Adt { fields } => {
                for (at, part) in fields {
                    let mut from = from.to_vec();
                    if let TyKind::Adt(d, _) = *self.cx.ty.kind(self.core(p.ty)) {
                        from.extend(self.field(d, *at as usize));
                    }
                    self.bind(part, &from);
                }
            }
            _ => {}
        }
    }

    fn assign(&mut self, place: &Expr, value: &Expr) {
        let mut at = place;
        while let E::UnwrapSome(x, _) | E::UnwrapVariant { expr: x, .. } | E::Downcast(x) = &at.kind
        {
            at = x;
        }
        match &at.kind {
            E::Local(l, _) => self.flow(value, Place::Local(self.f, *l)),
            E::Global(d) => self.flow(value, Place::Global(*d)),
            E::Field { base, index, .. } => {
                let of = self.of(base);
                self.flow.written.push((at.span, of));
                if let TyKind::Adt(d, _) = *self.cx.ty.kind(self.core(base.ty)) {
                    match self.field(d, *index as usize) {
                        Some(p) => self.flow(value, p),
                        None => {
                            let values = self.of(value);
                            self.store(values, base);
                        }
                    }
                }
            }
            E::Index { base, .. } => {
                let values = self.of(value);
                self.moved(&values, base);
                self.store(values, base);
            }
            _ => self.flow(value, Place::Heap),
        }
    }
}

impl Visit for Edges<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        let f = self.f;
        match &s.kind {
            S::Let {
                local,
                init: Some(e),
            } => {
                self.flow(e, Place::Local(f, *local));
                let fixed = (self.fns.get(&f.0))
                    .and_then(|d| d.body.locals.get(local.0 as usize))
                    .is_some_and(|l| !l.mutable);
                if let (true, Some(g)) = (fixed, self.function(e)) {
                    self.runs.borrow_mut().bind(f, *local, g);
                    self.followed.insert(peel(e));
                }
            }
            S::LetPat { pat, init } => {
                let from = self.of(init);
                self.bind(pat, &from);
            }
            S::ForOf { binding, iter, .. } => {
                let from = self.of(iter);
                self.bind(binding, &from);
            }
            S::Return(Some(e)) => self.flow(e, Place::Ret(f)),
            S::Try {
                catch: Some((Some(l), _)),
                ..
            } => self.flow.link(Place::Heap, Place::Local(f, *l)),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                self.assign(place, value)
            }
            E::Call { callee, args } => match callee {
                Callee::Def(d, _) if self.fns.contains_key(d) => {
                    let r = self.called(e, *d, args);
                    self.call(r, args)
                }
                Callee::Def(d, _) => {
                    let method = matches!(self.cx.defs.get(d.0 as usize), Some(Some(Def::Fn(f))) if f.self_ty.is_some());
                    // `Reflect.set(x, k, v)` and the like write to their first argument, and a
                    // record's methods to the record.
                    let reflect = self.cx.prelude_adt("Reflect").and_then(|r| self.cx.adt(r));
                    let writes = reflect.is_some_and(|r| r.methods.values().any(|m| m.def == *d))
                        || method
                            && (args.first())
                                .is_some_and(|x| record_args(self.cx, self.core(x.ty)).is_some());
                    if let (Some(x), true) = (args.first(), writes) {
                        let of = self.of(x);
                        self.flow.written.push((e.span, of));
                    }
                    if let Some(x) = args.first().filter(|_| method && self.reorders(*d)) {
                        let own = self.of(x);
                        self.moved(&own, x);
                    }
                    self.call_std(args, method)
                }
                Callee::Intrinsic(Intrinsic::Yield) => {
                    if let Some(v) = args.first() {
                        self.flow(v, Place::Ret(self.f));
                    }
                }
                Callee::Intrinsic(i) => {
                    if let (Intrinsic::AnySet | Intrinsic::AnySetIndex, Some(x)) = (i, args.first())
                    {
                        let of = self.of(x);
                        self.flow.written.push((e.span, of));
                        (args.iter().skip(1)).for_each(|a| self.flow(a, Place::Heap));
                    }
                    self.call_std(args, !keeps_nothing(*i));
                }
                Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                    for d in self.methods(callee, args) {
                        self.call((d, 0), args);
                    }
                    if let Some(x) = args.first() {
                        let of = self.of(x);
                        self.flow.written.push((e.span, of));
                    }
                    let into = self.slot_field(callee, args);
                    for a in args.iter().skip(1) {
                        self.flow(a, Place::Heap);
                        into.iter().for_each(|&p| self.flow(a, p));
                    }
                }
                Callee::Indirect(f) => match self.function(f) {
                    Some(r) => {
                        self.followed.insert(peel(f));
                        self.call(r, args)
                    }
                    None => args.iter().for_each(|a| self.flow(a, Place::Heap)),
                },
            },
            E::New { def, args, .. } => match self.cx.adt(*def) {
                Some(a) if self.std.contains(&a.span.file) => {
                    // A proxy hands its target to the traps, which are called through values.
                    if Some(*def) == self.cx.prelude_adt("Proxy") {
                        args.iter().for_each(|a| self.flow(a, Place::Heap));
                    }
                    self.call_std(args, false)
                }
                Some(a) => {
                    if let Some(c) = a.ctor.filter(|c| self.fns.contains_key(c)) {
                        let r = self.called(e, c, args);
                        self.call(r, args);
                    }
                }
                None => {}
            },
            E::AdtLit { def, fields, .. } => {
                for (at, x) in fields.iter().enumerate() {
                    if let Some(p) = self.field(*def, at) {
                        self.flow(x, p);
                    }
                }
            }
            E::Throw(x) => self.flow(x, Place::Heap),
            E::Closure(d) => {
                // Its captures are this function's variables.
                let r = self.closure(*d);
                for c in self.fns.get(d).into_iter().flat_map(|f| &f.captures) {
                    let (outer, inner) = (Place::Local(self.f, c.outer), Place::Local(r, c.inner));
                    self.flow.link(outer, inner);
                    self.flow.link(inner, outer);
                }
                if !self.followed.contains(&(e as *const Expr)) {
                    self.called_anywhere(r);
                }
            }
            E::FnRef(..) | E::Local(..) if !self.followed.contains(&(e as *const Expr)) => {
                if let Some(r) = self.function(e) {
                    self.called_anywhere(r);
                }
            }
            E::Match { scrutinee, arms } => {
                let from = self.of(scrutinee);
                for a in arms {
                    self.bind(&a.pat, &from);
                }
            }
            // An object made dynamic: what its fields hold is read by name from then on.
            E::ToDyn { expr: x, .. } => {
                if let TyKind::Adt(d, _) = *self.cx.ty.kind(self.core(x.ty)) {
                    let n = self.cx.adt(d).map_or(0, |a| a.fields.len());
                    let at: Vec<Place> = (0..n).filter_map(|at| self.field(d, at)).collect();
                    for p in at {
                        self.flow.link(p, Place::Heap);
                    }
                }
            }
            _ => {}
        }
    }
}
