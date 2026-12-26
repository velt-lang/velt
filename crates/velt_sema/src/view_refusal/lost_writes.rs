//! Which writes a copy would lose where the program could see it (#6861): a view's field gets a
//! value the object's own field can't hold (`w.v = "x"` of a `w: { v: number | string }`, the
//! object made as a `{ v: number }`). No copy is right then. The field of a literal held as an `any`
//! takes the value (view_refusal/open_fields.rs); any other object can't: the pair is a view all
//! the same, whose write is a `TypeError` as one through an `any` is. Both only where the program
//! also reads a field written that way of the object, or looks at the object whole
//! ([`Ctx::sees_write`]), or writes the object after a conversion, which the copy lacks; elsewhere a
//! copy shows nothing. A read of the same object at yet another type isn't looked for: it can't be
//! told from one of an object that was made with that type.
//!
//! What it reads before the write alone is no such read. The order in the file is that at run time
//! only where the code runs once: at the top of a module, or in a function called there in one
//! place, and in no loop that has both. Elsewhere what is read may be an object of an earlier call or
//! round, but not where it is a constant the literal was just given to
//! ([`Read::fresh`]). Anything read in another function may be read after the write.
//!
//! Nor is a read of another object of the type one: a `{ v: 1 }` that is never converted says nothing
//! of one that is. Whether the object read may be one converted is told by where both may come from
//! (`crate::copy_flow::Objects`).

use std::cell::RefCell;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::{Known, Uses};
use crate::any_iface_sites::std_def;
use crate::copy_flow::{self, CopyIndex, Objects, Store};
use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalDef, LocalId, Pat, PatKind, Stmt,
    StmtKind, TyId, TyKind,
};
use crate::object_copies::{self, holders::Holders, Seen};
use crate::visit_ref::{self as visit, Visit};

/// The types of an object and of its copy, and the fields both have.
type Shared = (TyId, TyId, Vec<String>);

/// Writes by the name of their field: at which type, and where.
type ByName = FxHashMap<String, Vec<(Option<TyId>, Span)>>;

/// Where the program's own code reads fields and makes objects.
#[derive(Default)]
pub(super) struct Reads {
    /// By a field's name: the object type it is read of, and where.
    fields: FxHashMap<String, Vec<(TyId, Read)>>,
    /// What the views' notes say ([`AnyReads`]), taken for the time the pairs are decided.
    any: AnyReads,
    /// Where each object type's values are looked at whole, and where a field of one is read, once
    /// asked for: many pairs ask.
    whole: FxHashMap<TyId, Vec<Span>>,
    read: FxHashMap<(TyId, String), Vec<Read>>,
    /// The writes of the program ([`Uses`]) and those of [`AnyReads`], by the field's name.
    uses: Option<ByName>,
    writes: ByName,
    /// The function each place asked about is in ([`Self::home`]).
    homes: RefCell<FxHashMap<Span, Option<(DefId, Span)>>>,
    /// The values that may be any object (a variable or a call's result of type `any`), other
    /// than to read a member of, and whether it is a variable of the program's: one of the
    /// compiler's stands where the look does, and may hold anything.
    anys: Vec<(Span, bool)>,
    /// Where a function of the program's, or one that isn't known, is called.
    calls: Vec<Span>,
    /// Its functions, `main`s apart, and its loops.
    functions: Vec<(DefId, Span)>,
    /// Where a function is called or taken as a value.
    used: Vec<(DefId, Span)>,
    loops: Vec<Span>,
    /// Which values may be one object, once asked for.
    objects: Option<Objects>,
    /// Where the objects read, looked at or written may come from, and which of these is that of the
    /// one at a place.
    of: Vec<Vec<Store>>,
    of_at: FxHashMap<Span, u32>,
    /// The conversions of a dynamic value: to which type, and where the value may come from.
    casts: Vec<(TyId, Vec<Store>)>,
    /// The writes of constructors to their own `this`: made before anything converts it.
    filled: FxHashSet<Span>,
    /// Where the names of an object's keys are listed (`Object.keys(o)`), which a copy has too, and
    /// where a call gives anything else, which may be the values.
    names: FxHashSet<Span>,
    called: FxHashSet<Span>,
}

/// Where a field is read.
#[derive(Clone, Copy)]
struct Read {
    at: Span,
    /// The literal, where it is read of a constant that is given one in the same function.
    fresh: Option<Span>,
    /// Where the object may come from ([`Reads::of`]).
    of: Option<u32>,
}

/// The reads through an `any`, and the looks at a whole value (`Views::reads`).
#[derive(Clone, Default)]
pub(crate) struct AnyReads {
    /// The name read (empty: one known only at run time) and where.
    pub names: Vec<(String, Span)>,
    /// The type looked at and where.
    pub looks: Vec<(TyId, Span)>,
    /// The looks that may be at the names of the keys alone.
    pub keys: Vec<Span>,
    /// The writes to a field: at which type (`None`: through an `any`), its name, as in `names`, and
    /// where.
    pub writes: Vec<(Option<TyId>, String, Span)>,
}

crate::units::codec::structs! {
    AnyReads { names, looks, keys, writes }
}

fn within(a: Span, b: Span) -> bool {
    a.file == b.file && b.lo <= a.lo && a.hi <= b.hi
}

/// Gathers [`Reads`] of one body.
struct Gather<'a, 'c, 'm> {
    cx: &'a Ctx<'m>,
    out: &'c mut Reads,
    /// The places assigned to, which are not read.
    stored: Vec<*const Expr>,
    /// The values a member is read of.
    based: Vec<*const Expr>,
    /// The patterns noted with what they take apart.
    noted: Vec<*const Pat>,
    /// The body's variables, and the literals of its constants.
    locals: &'a [LocalDef],
    made: FxHashMap<LocalId, Span>,
    /// The function, and the objects the program makes.
    f: DefId,
    objects: &'a CopyIndex,
    /// The places of the looks.
    looks: &'a FxHashSet<Span>,
}

impl Gather<'_, '_, '_> {
    /// Is `e` the `this` of the constructor walked?
    fn own_this(&self, e: &Expr) -> bool {
        let E::Local(l, _) = &e.kind else {
            return false;
        };
        let class = self.cx.class_of(e.ty).and_then(|c| self.cx.adt(c.0));
        class.is_some_and(|a| a.ctor == Some(self.f))
            && (self.locals.get(l.0 as usize)).is_some_and(|l| l.name == "this")
    }

    /// The entry of `Reads::of` for the place `at`.
    fn place(&mut self, at: Span) -> u32 {
        let of = &mut self.out.of;
        *self.out.of_at.entry(at).or_insert_with(|| {
            of.push(vec![]);
            of.len() as u32 - 1
        })
    }

    /// Notes `e` where it is one of the values a look is at: the look's own expression, or one written
    /// within it (`JSON.stringify(x)`), and not what the compiler makes for it.
    fn looked(&mut self, e: &Expr) {
        // One that shows primitives alone is at no object.
        if self.looks.contains(&e.span) {
            self.place(e.span);
        }
        let written = match &e.kind {
            E::Local(l, _) => self.named(*l),
            E::Call { callee, .. } => match callee {
                Callee::Def(d, _) => !std_def(self.cx, *d) || !self.looks.contains(&e.span),
                Callee::Intrinsic(_) => !self.looks.contains(&e.span),
                _ => true,
            },
            E::Global(_) | E::Field { .. } | E::Index { .. } | E::New { .. } | E::AdtLit { .. } => {
                true
            }
            _ => false,
        };
        if !written || self.cx.no_object(e.ty) {
            return;
        }
        for at in self.looks.iter().filter(|&&at| within(e.span, at)) {
            self.object(*at, e);
        }
    }

    /// Is `t` the type of names, or of a list of them?
    fn lists(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Array(e) => *self.cx.ty.kind(*e) == TyKind::Str,
            _ => self.cx.no_object(t),
        }
    }

    /// Notes whether `e` lists names.
    fn names(&mut self, e: &Expr) {
        let literal = |x: &Expr| matches!(x.kind, E::Lit(_));
        match &e.kind {
            E::Call { callee, .. } => match callee {
                Callee::Intrinsic(Intrinsic::AnyKeys) => _ = self.out.names.insert(e.span),
                Callee::Def(..) if !self.lists(e.ty) => _ = self.out.called.insert(e.span),
                _ => {}
            },
            E::ArrayLit(xs) if xs.iter().all(literal) => _ = self.out.names.insert(e.span),
            _ => {}
        }
    }

    /// Is `l` a variable of the program's? One of the compiler's stands where the look does, and may
    /// hold anything.
    fn named(&self, l: LocalId) -> bool {
        (self.locals.get(l.0 as usize)).is_some_and(|l| !l.name.starts_with(['<', '#']))
    }

    /// Notes where the object `base`, read or written at `at`, may come from.
    fn object(&mut self, at: Span, base: &Expr) -> u32 {
        let mut from = copy_flow::sources(self.f, base, self.objects);
        // What an array, a tuple or a record holds was put there.
        let core = self.cx.view_core(base.ty);
        let whole = self.cx.dynamic(core).is_some()
            || self.cx.is_object_type(core)
            || self.cx.class_of(core).is_some();
        if !whole {
            from.push(Store::Heap);
        }
        let i = self.place(at);
        self.out.of[i as usize].extend(from);
        i
    }

    /// The read at `at` of a field of `base`.
    fn read(&mut self, at: Span, mut base: &Expr) -> Read {
        while let E::Upcast(x) | E::Cast(x) | E::UnwrapSome(x, _) = &base.kind {
            base = x;
        }
        let fresh = match &base.kind {
            E::Local(l, _) => self.made.get(l).copied(),
            _ => None,
        };
        let of = Some(self.object(at, base));
        Read { at, fresh, of }
    }
}

impl Gather<'_, '_, '_> {
    /// Notes the fields that pattern `p` itself takes.
    fn pattern(&mut self, p: &Pat, read: Read) {
        if let PatKind::Adt { fields } = &p.kind {
            for (i, _) in fields {
                if let Some((t, name)) = self.cx.field_name(p.ty, *i) {
                    self.out.fields.entry(name).or_default().push((t, read));
                }
            }
        }
    }
}

impl Visit for Gather<'_, '_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        if matches!(s.kind, StmtKind::While { .. } | StmtKind::ForOf { .. }) {
            self.out.loops.push(s.span);
        }
        let (local, init) = match &s.kind {
            StmtKind::Let {
                local,
                init: Some(init),
            } => (local, init),
            StmtKind::LetPat { pat, init } => {
                let read = self.read(pat.span, init);
                self.pattern(pat, read);
                self.noted.push(pat);
                return;
            }
            _ => return,
        };
        let constant = (self.locals.get(local.0 as usize)).is_some_and(|l| !l.mutable);
        if constant && matches!(init.kind, E::AdtLit { .. }) {
            self.made.insert(*local, init.span);
        }
    }

    fn pat(&mut self, p: &Pat) {
        if self.noted.contains(&(p as *const Pat)) {
            return;
        }
        self.pattern(
            p,
            Read {
                at: p.span,
                fresh: None,
                of: None,
            },
        );
    }

    fn expr(&mut self, e: &Expr) {
        self.looked(e);
        self.names(e);
        match &e.kind {
            E::Assign { place, .. } => {
                let mut place = &**place;
                if let E::Field { base, .. } = &place.kind {
                    self.object(e.span, base);
                    if self.own_this(base) {
                        self.out.filled.insert(e.span);
                    }
                }
                self.stored.push(place);
                while let E::UnwrapSome(x, _) | E::UnwrapVariant { expr: x, .. } | E::Downcast(x) =
                    &place.kind
                {
                    place = x;
                    self.stored.push(place);
                }
            }
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } => {
                if let (Intrinsic::AnyGet | Intrinsic::AnyIndex, Some(x)) = (i, args.first()) {
                    self.based.push(x);
                    self.object(e.span, x);
                }
                if let (Intrinsic::AnyTo | Intrinsic::AnyToExact, [x]) = (i, &args[..]) {
                    let from = copy_flow::sources(self.f, x, self.objects);
                    self.out.casts.push((self.cx.view_core(e.ty), from));
                }
            }
            E::FnRef(d, _) | E::Closure(d) => self.out.used.push((*d, e.span)),
            E::Local(..) | E::Global(_) | E::Call { .. } => {
                if let E::Call {
                    callee: Callee::Def(d, _),
                    ..
                } = &e.kind
                {
                    self.out.used.push((*d, e.span));
                }
                let named = match &e.kind {
                    E::Local(l, _) => self.named(*l),
                    E::Global(_) => true,
                    _ => {
                        self.out.calls.push(e.span);
                        false
                    }
                };
                if self.cx.any_or_list(e.ty) && !self.based.contains(&(e as *const Expr)) {
                    self.out.anys.push((e.span, named));
                }
            }
            E::Field { .. } if self.stored.contains(&(e as *const Expr)) => {}
            E::Field { base, .. } => {
                if let Some((t, name)) = self.cx.field_place(e) {
                    let read = self.read(e.span, base);
                    self.out.fields.entry(name).or_default().push((t, read));
                }
            }
            _ => {}
        }
    }
}

impl Ctx<'_> {
    /// Notes the reads through an `any` and the looks at whole values among `seen`, in the
    /// program's own code.
    pub(crate) fn note_any_reads(
        &mut self,
        seen: &[(TyId, Span, Seen)],
        keys: &[String],
        writes: &[object_copies::Write],
    ) {
        let mut out = AnyReads::default();
        let std = |at: Span| (self.modules.iter()).any(|m| m.is_std && m.file == at.file);
        out.writes = (writes.iter())
            .filter(|w| (w.ty.is_some() || w.dynamic || w.view) && !std(w.span))
            .map(|w| {
                let at = w.ty.filter(|_| !(w.dynamic || w.view));
                (at, w.name.clone(), w.span)
            })
            .collect();
        for &(t, at, how) in seen {
            if std(at) {
                continue;
            }
            match how {
                Seen::Read(i) => out.names.push((keys[i as usize].clone(), at)),
                Seen::ReadAny => out.names.push((String::new(), at)),
                // A spread is noted where the value is.
                Seen::Spread(_) if self.dynamic(t).is_some() => out.names.push((String::new(), at)),
                Seen::Printed | Seen::Serialized | Seen::Keys | Seen::Spread(_) => {
                    if how == Seen::Keys {
                        out.keys.push(at);
                    }
                    out.looks.push((t, at))
                }
                _ => {}
            }
        }
        self.object_impls.views.reads = out;
    }

    /// Is `t` an `any`, or an array of them?
    fn any_or_list(&self, t: TyId) -> bool {
        let core = self.view_core(t);
        match self.ty.kind(core) {
            TyKind::Array(e) => self.any_or_list(*e),
            _ => self.dynamic(core).is_some(),
        }
    }

    /// Is a value of type `t` a primitive?
    fn no_object(&self, t: TyId) -> bool {
        matches!(
            self.ty.kind(self.view_core(t)),
            TyKind::Str | TyKind::Bool | TyKind::Int(_) | TyKind::Float(_) | TyKind::Literal(_)
        )
    }

    /// Which values of the program may be one object. `looks`: where values are looked at whole.
    fn one_objects(&mut self, looks: &FxHashSet<Span>) -> Objects {
        let mut made: Vec<(Span, TyId)> = vec![];
        // A function of std's that shows a value keeps none.
        let mut shown = looks.clone();
        for (i, d) in self.defs.iter().enumerate() {
            if std_def(self, DefId(i as u32)) {
                continue;
            }
            let mut note = |e: &Expr| match &e.kind {
                E::AdtLit { .. } | E::New { .. } => made.push((e.span, e.ty)),
                E::Call { callee, args } if looks.contains(&e.span) => {
                    let std = match callee {
                        Callee::Def(d, _) => std_def(self, *d),
                        callee => matches!(callee, Callee::Intrinsic(_)),
                    };
                    if std {
                        shown.extend(args.iter().map(|a| a.span));
                    }
                }
                E::ArrayLit(xs) if looks.contains(&e.span) => {
                    shown.extend(xs.iter().map(|x| x.span));
                }
                _ => {}
            };
            match d {
                Some(Def::Fn(f)) => visit::exprs(&f.body.block, &mut note),
                Some(Def::Global(x)) => visit::exprs_in(&x.init, &mut note),
                _ => {}
            }
        }
        Objects::new(self, &made, &shown)
    }

    fn gather_reads(&mut self) -> Reads {
        let mut out = Reads::default();
        let looks: FxHashSet<Span> = (self.object_impls.views.reads.looks.iter())
            .map(|l| l.1)
            .collect();
        let objects = self.one_objects(&looks);
        for (i, d) in self.defs.iter().enumerate() {
            if std_def(self, DefId(i as u32)) {
                continue;
            }
            let locals = match d {
                Some(Def::Fn(f)) => &f.body.locals[..],
                _ => &[],
            };
            let mut g = Gather {
                cx: self,
                out: &mut out,
                stored: vec![],
                based: vec![],
                noted: vec![],
                locals,
                made: FxHashMap::default(),
                f: match d {
                    Some(Def::Fn(_)) => DefId(i as u32),
                    _ => copy_flow::GLOBAL,
                },
                objects: &objects.made,
                looks: &looks,
            };
            match d {
                Some(Def::Fn(f)) => {
                    visit::block(&f.body.block, &mut g);
                    if f.name != "main" && !f.name.ends_with("::main") {
                        out.functions.push((DefId(i as u32), f.body.block.span));
                    }
                }
                Some(Def::Global(x)) => visit::expr(&x.init, &mut g),
                _ => {}
            }
        }
        out.objects = Some(objects);
        out.any = self.object_impls.views.reads.clone();
        for (at, name, span) in std::mem::take(&mut out.any.writes) {
            out.writes.entry(name).or_default().push((at, span));
        }
        out
    }

    /// Could the program tell a copy of an object at type `to` by a write to a field of one of
    /// `pairs`, the types of the two and of the objects in them: one through the type that
    /// the object lacks then ([`Self::loses`]), or one to the object that the copy lacks, made
    /// after a conversion?
    pub(super) fn sees_write(
        &mut self,
        to: TyId,
        pairs: &FxHashSet<(TyId, TyId)>,
        uses: &Uses,
        known: &mut Known,
    ) -> bool {
        let mut reads = self.reads(known);
        let written = self.converted(to, pairs.len() > 1, &mut reads);
        known.reads = Some(reads);
        let written = written.as_ref();
        for (from, name) in std::mem::take(&mut known.dynamic_writes) {
            if self.loses((from, &name), (Span::DUMMY, written), known) {
                return true;
            }
        }
        let mut pairs: Vec<_> = pairs.iter().copied().collect();
        pairs.sort_unstable();
        let mut shared: Vec<Shared> = vec![];
        for (from, to) in pairs {
            let has = self.view_fields(from).unwrap_or_default();
            let mut names = self.view_fields(to).unwrap_or_default();
            names.retain(|f| has.iter().any(|h| h.0 == f.0));
            shared.push((from, to, names.into_iter().map(|f| f.0).collect()));
        }
        let mut reads = self.reads(known);
        let writes = reads.uses.take().unwrap_or_else(|| {
            let mut out = ByName::default();
            for w in &uses.writes {
                let name = out.entry(w.name.clone()).or_default();
                name.push((w.at, w.span));
            }
            out
        });
        known.reads = Some(reads);
        let mut seen = false;
        for (from, to, names) in &shared {
            seen = seen
                || names.iter().any(|name| {
                    (writes.get(name).into_iter().flatten())
                        .filter(|w| w.0.is_none_or(|t| t == *to))
                        .any(|w| self.loses((*from, name), (w.1, written), known))
                });
        }
        let mut reads = self.reads(known);
        reads.uses = Some(writes);
        known.reads = Some(reads);
        if seen {
            return true;
        }
        // One through an `any` may be to the view, whose copy has it. An object that takes any value
        // is right as a view all the same; another would stop.
        let any = !known.opens.is_empty() || !known.dynamic.has(self, to);
        self.written_after(to, (&shared, any), written, known)
    }

    /// Is a field of `shared` written on the object itself (through an `any`, where `any`, or at its own type)
    /// other than plainly before each conversion to type `to`?
    fn written_after(
        &mut self,
        to: TyId,
        (shared, any): (&[Shared], bool),
        written: Option<&FxHashSet<Store>>,
        known: &mut Known,
    ) -> bool {
        let views = &self.object_impls.views;
        let mut casts: Vec<Span> =
            (views.given.iter().filter(|g| g.0 == to).map(|g| g.1)).collect();
        if casts.is_empty() || views.targets.contains(&to) || views.members.contains(&to) {
            casts.extend(&views.casts);
        }
        let reads = self.reads(known);
        let unknown = String::new();
        let after = shared.iter().any(|(from, _, names)| {
            (names.iter().chain([&unknown]))
                .flat_map(|n| reads.writes.get(n).into_iter().flatten())
                .filter(|w| match w.0 {
                    None => any,
                    Some(t) => t == *from || self.one_type(t, *from),
                })
                .any(|w| {
                    let of = reads.of_at.get(&w.1).copied();
                    !casts.iter().all(|&c| reads.before(w.1, c))
                        && !reads.filled.contains(&w.1)
                        && reads.may_be(of, written)
                })
        });
        known.reads = Some(reads);
        after
    }

    /// Could the program see that the write at `w` (`DUMMY` where that isn't known) to field `name`
    /// of a view never reached the object of type `from` (module docs)? `written`: where the objects
    /// viewed may come from ([`Self::converted`]).
    fn loses(
        &mut self,
        (from, name): (TyId, &str),
        (w, written): (Span, Option<&FxHashSet<Store>>),
        known: &mut Known,
    ) -> bool {
        let mut reads = self.reads(known);
        let key = (from, name.to_string());
        if !reads.read.contains_key(&key) {
            let at = self.read_at(key.clone(), &mut reads);
            reads.read.insert(key.clone(), at);
        }
        let lost = reads.read[&key]
            .iter()
            .any(|&r| !reads.earlier(r, w) && reads.may_be(r.of, written));
        known.reads = Some(reads);
        lost
    }

    /// Where the objects converted to type `to` may come from; `None` where a conversion is at no place
    /// known here (a generic function's, a union's member). `within`: also those in the fields of
    /// others, or in an array.
    fn converted(&mut self, to: TyId, within: bool, reads: &mut Reads) -> Option<FxHashSet<Store>> {
        let views = &self.object_impls.views;
        if views.generic || views.members.contains(&to) || views.given.contains(&(to, Span::DUMMY))
        {
            return None;
        }
        let heap = within || views.elements.contains(&to);
        let mut from: Vec<Store> = vec![];
        let mut found = heap;
        for (t, of) in &reads.casts {
            if *t == to || self.one_type(*t, to) {
                found = true;
                from.extend(of);
            }
        }
        from.extend(heap.then_some(Store::Heap));
        found.then(|| reads.objects.as_ref().map(|o| o.origins(&from)))?
    }

    /// The program's reads, gathered once.
    fn reads(&mut self, known: &mut Known) -> Reads {
        known.reads.take().unwrap_or_else(|| self.gather_reads())
    }

    /// Where field `name` of an object of type `from` may be read, also by a look at it whole.
    fn read_at(&mut self, (from, name): (TyId, String), reads: &mut Reads) -> Vec<Read> {
        let of = self.class_chain(from);
        let mut at: Vec<Read> = vec![];
        let of_at = &reads.of_at;
        let look = |at: Span| Read {
            at,
            fresh: None,
            of: of_at.get(&at).copied(),
        };
        for (t, span) in reads.fields.get(&name).into_iter().flatten() {
            if of.iter().any(|&x| x == *t || self.one_type(x, *t)) {
                at.push(*span);
            }
        }
        let names = reads.any.names.iter();
        at.extend(
            names
                .filter(|n| n.0.is_empty() || n.0 == name)
                .map(|n| look(n.1)),
        );
        if !reads.whole.contains_key(&from) {
            let (mut whole, mut holders) = (vec![], Holders::default());
            for &(t, span) in &reads.any.looks {
                if reads.lists_names(span) {
                    continue;
                }
                let any = self.any_or_list(t)
                    && (reads.anys.iter())
                        .any(|&(a, named)| (named || a != span) && within(a, span));
                if any || holders.holds(self, t, &mut |_, x| x == from) {
                    whole.push(span);
                }
            }
            reads.whole.insert(from, whole);
        }
        at.extend(reads.whole[&from].iter().map(|&s| look(s)));
        at
    }
}

impl Reads {
    /// Is the look at `at` one at the names of an object's keys alone?
    fn lists_names(&self, at: Span) -> bool {
        self.any.keys.contains(&at) && self.names.contains(&at) && !self.called.contains(&at)
    }

    /// May the object of `of` be one of those from `written` ([`Ctx::converted`])? Not where nothing
    /// says so for sure.
    fn may_be(&self, of: Option<u32>, written: Option<&FxHashSet<Store>>) -> bool {
        let (Some(of), Some(written), Some(o)) = (of, written, &self.objects) else {
            return true;
        };
        !o.origins(&self.of[of as usize]).is_disjoint(written)
    }

    /// Is `r` plainly read before the write at `w` (module docs)?
    fn earlier(&self, r: Read, w: Span) -> bool {
        if self.before(r.at, w) {
            return true;
        }
        // Of an object just made here, with no call between that may have written it, and in each
        // loop the write is in.
        let Some(lit) = r.fresh.filter(|_| r.at.file == w.file && r.at.hi <= w.hi) else {
            return false;
        };
        self.home(r.at).map(|h| h.0) == self.home(w).map(|h| h.0)
            && (self.loops.iter()).all(|&l| !within(w, l) || within(lit, l))
            && !(self.calls.iter()).any(|c| c.file == lit.file && lit.hi <= c.lo && c.hi <= r.at.lo)
    }

    /// Does the code at `r` run before that at `w`, each time either does?
    fn before(&self, r: Span, w: Span) -> bool {
        // A value read for the write itself comes before it too.
        if w == Span::DUMMY || r.file != w.file || r.hi > w.hi {
            return false;
        }
        let home = self.home(r);
        home.map(|h| h.0) == self.home(w).map(|h| h.0)
            && !(self.loops.iter()).any(|&l| within(w, l) && within(r, l))
            && home.is_none_or(|h| self.once(h.0))
    }

    fn looped(&self, at: Span) -> bool {
        self.loops.iter().any(|&l| within(at, l))
    }

    /// Is `f` called in one place alone, at the top of a module and in no loop?
    fn once(&self, f: DefId) -> bool {
        let mut used = self.used.iter().filter(|u| u.0 == f);
        match (used.next(), used.next()) {
            (Some(&(_, at)), None) => self.home(at).is_none() && !self.looped(at),
            _ => false,
        }
    }

    /// The function `at` is in, if any: the innermost.
    fn home(&self, at: Span) -> Option<(DefId, Span)> {
        if let Some(home) = self.homes.borrow().get(&at) {
            return *home;
        }
        let of = self.functions.iter().filter(|f| within(at, f.1));
        let home = of.min_by_key(|f| f.1.hi - f.1.lo).copied();
        self.homes.borrow_mut().insert(at, home);
        home
    }
}
