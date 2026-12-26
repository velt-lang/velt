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
//! place, the write in no loop. Elsewhere what is read may be an object of an earlier call or
//! round, but not where it is a constant the literal was just given to
//! ([`Read::fresh`]), nor where it is a variable's of the round the write is in ([`Read::of`]: the
//! elements of a list are taken for different objects). What another function reads is read where
//! that is called.
//!
//! Nor is one of another object ([`Objects`]).

use std::cell::RefCell;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::which_object::Objects;
use super::{Known, Uses};
use crate::any_iface_sites::std_def;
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
    /// Where a function is called (`true`) or taken as a value.
    used: Vec<(DefId, Span, bool)>,
    loops: Vec<Span>,
    /// Which objects the places have, once asked for.
    objects: Option<Rc<Objects>>,
}

/// Where a field is read.
#[derive(Clone, Copy)]
struct Read {
    at: Span,
    /// The literal, where it is read of a constant that is given one in the same function.
    fresh: Option<Span>,
    /// Where the variable it is read of is declared.
    of: Option<Span>,
}

/// The reads through an `any`, and the looks at a whole value (`Views::reads`).
#[derive(Clone, Default)]
pub(crate) struct AnyReads {
    /// The name read (empty: one known only at run time) and where.
    pub names: Vec<(String, Span)>,
    /// The type looked at and where.
    pub looks: Vec<(TyId, Span)>,
    /// The writes to a field: at which type (`None`: through an `any`), its name, as in `names`, and
    /// where.
    pub writes: Vec<(Option<TyId>, String, Span)>,
}

crate::units::codec::structs! {
    AnyReads { names, looks, writes }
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
    /// Where each variable is declared.
    declared: FxHashMap<LocalId, Span>,
}

impl Gather<'_, '_, '_> {
    /// The read at `at` of a field of `base`.
    fn read(&self, at: Span, mut base: &Expr) -> Read {
        while let E::Upcast(x) | E::Cast(x) | E::UnwrapSome(x, _) = &base.kind {
            base = x;
        }
        let (fresh, of) = match &base.kind {
            E::Local(l, _) => (self.made.get(l).copied(), self.declared.get(l).copied()),
            _ => (None, None),
        };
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
        if let StmtKind::ForOf { binding, .. } = &s.kind {
            if let PatKind::Binding(l, _) = binding.kind {
                self.declared.insert(l, s.span);
            }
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
        self.declared.insert(*local, s.span);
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
        match &e.kind {
            E::Assign { place, .. } => {
                let mut place = &**place;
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
                }
            }
            E::FnRef(d, _) | E::Closure(d) => self.out.used.push((*d, e.span, false)),
            E::Local(..) | E::Global(_) | E::Call { .. } => {
                if let E::Call {
                    callee: Callee::Def(d, _),
                    ..
                } = &e.kind
                {
                    self.out.used.push((*d, e.span, true));
                }
                let named = match &e.kind {
                    E::Local(l, _) => (self.locals.get(l.0 as usize))
                        .is_some_and(|l| !l.name.starts_with(['<', '#'])),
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

    fn gather_reads(&self) -> Reads {
        let mut out = Reads::default();
        for (i, d) in self.defs.iter().enumerate() {
            // What a generator wrote (`JSON.stringify`'s writer of a type) looks where it is called.
            let written = |d: &Def| matches!(d, Def::Fn(f) if self.in_generated_file(f.span));
            if std_def(self, DefId(i as u32)) || d.as_ref().is_some_and(written) {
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
                declared: FxHashMap::default(),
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
        for (from, name) in std::mem::take(&mut known.dynamic_writes) {
            if self.loses((from, &name), Span::DUMMY, known) {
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
                        .any(|w| self.loses((*from, name), w.1, known))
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
        self.written_after(to, (&shared, any), known)
    }

    /// Is a field of `shared` written on the object itself (through an `any`, where `any`, or at its own type)
    /// other than plainly before each conversion to type `to`?
    fn written_after(
        &mut self,
        to: TyId,
        (shared, any): (&[Shared], bool),
        known: &mut Known,
    ) -> bool {
        let views = &self.object_impls.views;
        let mut casts: Vec<Span> =
            (views.given.iter().filter(|g| g.0 == to).map(|g| g.1)).collect();
        if casts.is_empty() || views.targets.contains(&to) || views.members.contains(&to) {
            casts.extend(&views.casts);
        }
        let mut reads = self.reads(known);
        let objects = self.objects(&mut reads);
        let unknown = String::new();
        let mut after = false;
        for (from, _, names) in shared {
            for w in (names.iter().chain([&unknown]))
                .flat_map(|n| reads.writes.get(n).into_iter().flatten())
            {
                let is = match w.0 {
                    None => any,
                    Some(t) => t == *from || self.one_type(t, *from),
                };
                after |= is
                    && casts.iter().any(|&c| {
                        !reads.before(w.1, c)
                            && objects.may_be_one(w.1, c, &mut |t| self.made_as(t, *from))
                    });
            }
        }
        known.reads = Some(reads);
        after
    }

    /// Could the program see that the write at `w` (`DUMMY` where that isn't known) to field `name`
    /// of a view never reached the object of type `from` (module docs)?
    fn loses(&mut self, (from, name): (TyId, &str), w: Span, known: &mut Known) -> bool {
        let mut reads = self.reads(known);
        let key = (from, name.to_string());
        if !reads.read.contains_key(&key) {
            let at = self.read_at(key.clone(), &mut reads);
            reads.read.insert(key.clone(), at);
        }
        let objects = self.objects(&mut reads);
        let lost = (reads.read[&key].iter()).any(|&r| {
            !reads.earlier(r, w) && objects.may_be_one(r.at, w, &mut |t| self.made_as(t, from))
        });
        known.reads = Some(reads);
        lost
    }

    /// Is an object made as a `t` one of type `from`?
    fn made_as(&mut self, t: TyId, from: TyId) -> bool {
        let t = self.view_core(t);
        t == from || self.one_type(t, from)
    }

    /// Which objects the places of the program have ([`Objects`]), worked out once.
    fn objects(&self, reads: &mut Reads) -> Rc<Objects> {
        let views = &self.object_impls.views;
        let asked = || {
            let any = &reads.any;
            let mut out: FxHashSet<Span> = any.names.iter().map(|n| n.1).collect();
            out.extend(any.looks.iter().map(|l| l.1));
            out.extend(reads.writes.values().flatten().map(|w| w.1));
            out.extend(views.casts.iter().copied());
            out.extend(views.given.iter().map(|g| g.1));
            out
        };
        let objects = match &reads.objects {
            Some(known) => known.clone(),
            None => Rc::new(Objects::of(self, &asked())),
        };
        reads.objects = Some(objects.clone());
        objects
    }

    /// The program's reads, gathered once.
    fn reads(&self, known: &mut Known) -> Reads {
        known.reads.take().unwrap_or_else(|| self.gather_reads())
    }

    /// Where field `name` of an object of type `from` may be read, also by a look at it whole.
    fn read_at(&mut self, (from, name): (TyId, String), reads: &mut Reads) -> Vec<Read> {
        let of = self.class_chain(from);
        let mut at: Vec<Read> = vec![];
        let look = |at: Span| Read {
            at,
            fresh: None,
            of: None,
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
    /// Is `r` plainly read before the write at `w` (module docs)?
    fn earlier(&self, r: Read, w: Span) -> bool {
        if self.before(r.at, w) || self.called_before(r.at, w) || self.round_before(r, w, 0) {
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

    /// Does all that runs the code at `r` plainly come before all that runs the write at `w`?
    fn called_before(&self, r: Span, w: Span) -> bool {
        let (mut reads, mut writes) = (vec![], vec![]);
        self.runs(r, 0, &mut reads)
            && self.runs(w, 0, &mut writes)
            && (reads.iter())
                .all(|r| (writes.iter()).all(|w| r != w && r.file == w.file && r.hi <= w.hi))
    }

    /// Adds to `out` where the top of a module runs the code at `at`, itself or by a call; `false`
    /// where that isn't plain.
    fn runs(&self, at: Span, depth: u32, out: &mut Vec<Span>) -> bool {
        if at == Span::DUMMY || self.looped(at) && self.home(at).is_none() || depth > 8 {
            return false;
        }
        let Some((f, _)) = self.home(at) else {
            out.push(at);
            return true;
        };
        let mut calls = self.used.iter().filter(|u| u.0 == f).peekable();
        calls.peek().is_some() && calls.all(|&(_, at, call)| call && self.runs(at, depth + 1, out))
    }

    /// Is `r` read of a variable of the round of each loop the write at `w` is in, before it, in code
    /// that runs once otherwise?
    fn same_round(&self, r: Read, w: Span) -> bool {
        let Some(of) = r.of.filter(|_| r.at.file == w.file && r.at.hi <= w.hi) else {
            return false;
        };
        let home = self.home(r.at);
        home.map(|h| h.0) == self.home(w).map(|h| h.0)
            && home.is_none_or(|h| self.once(h.0))
            && (self.loops.iter()).all(|&l| !within(w, l) || l == of || within(of, l))
    }

    /// [`Self::same_round`], where the write may be in a function that is called there.
    fn round_before(&self, r: Read, w: Span, depth: u32) -> bool {
        if depth > 8 || self.same_round(r, w) {
            return depth <= 8;
        }
        let Some((f, _)) = self.home(w).filter(|_| w != Span::DUMMY) else {
            return false;
        };
        let mut calls = self.used.iter().filter(|u| u.0 == f).peekable();
        calls.peek().is_some()
            && calls.all(|&(_, at, call)| call && self.round_before(r, at, depth + 1))
    }

    /// Does the code at `r` run before that at `w`, and neither again?
    fn before(&self, r: Span, w: Span) -> bool {
        // A value read for the write itself comes before it too.
        if w == Span::DUMMY || r.file != w.file || r.hi > w.hi {
            return false;
        }
        let home = self.home(r);
        home.map(|h| h.0) == self.home(w).map(|h| h.0)
            && !self.looped(w)
            && home.is_none_or(|h| self.once(h.0))
    }

    fn looped(&self, at: Span) -> bool {
        self.loops.iter().any(|&l| within(at, l))
    }

    /// Is `f` called in one place alone, at the top of a module and in no loop?
    fn once(&self, f: DefId) -> bool {
        let mut used = self.used.iter().filter(|u| u.0 == f);
        match (used.next(), used.next()) {
            (Some(&(_, at, _)), None) => self.home(at).is_none() && !self.looped(at),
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
