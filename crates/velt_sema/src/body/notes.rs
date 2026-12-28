//! What a body's check notes for the passes after it (#7066): each body's in lists of its own.
//!
//! While a body is checked, the lists of `Ctx` below hold what that body noted, and nothing else:
//! [`super::recheck::enter`] takes the ones of the body around it out ([`Lists::take`]), and
//! `leave` puts them back and hands what the body noted to the body around it as one [`Node`], with
//! those of the bodies it checked meanwhile. So taking a body back is dropping its node, whatever
//! was checked before or after it, and no list has to be searched for whose entries are whose.
//! A look at such a list during a check sees the body's own only; [`Ctx::all_diags`] has them all.
//!
//! When the outermost check ends, its node is written out into the lists of `Ctx`
//! ([`Node::write_out`]), each body's at the place where it was checked, for the passes to read.
//!
//! What has to be found by other bodies while it is made (every function, the values of classes,
//! the constants kept in the module state) is not in such a list; which of it a body made is
//! ([`Made`]).

use super::recheck::once_done::OnceDone;
use crate::ctx::Ctx;
use crate::hir::{DefId, LocalId, TyId};

/// The lists: a field for each, its type, and where `Ctx` has it.
macro_rules! lists {
    ($($name:ident: $of:ty = $($at:ident).+;)*) => {
        /// The lists one body notes in.
        #[derive(Clone, Default)]
        pub(crate) struct Lists {
            $(pub(super) $name: Vec<$of>,)*
            pub(super) made: Made,
            pub(super) ide: Option<Ide>,
        }

        /// How long each list is.
        #[derive(Clone, Copy, Default, PartialEq, Debug)]
        pub(crate) struct Lens {
            $(pub(super) $name: u32,)*
            pub(super) made: MadeLens,
            pub(super) ide: [u32; 3],
        }

        impl Lists {
            /// Exchanges these lists with those of `cx`; most are empty in both.
            fn swap(&mut self, cx: &mut Ctx) {
                $(if !(self.$name.is_empty() && cx.$($at).+.is_empty()) {
                    std::mem::swap(&mut self.$name, &mut cx.$($at).+);
                })*
                std::mem::swap(&mut self.made, &mut cx.made);
                if let Some(r) = cx.ide.as_mut() {
                    let ide = self.ide.get_or_insert_default();
                    std::mem::swap(&mut ide.refs, &mut r.refs);
                    std::mem::swap(&mut ide.types, &mut r.types);
                    std::mem::swap(&mut ide.scopes, &mut r.scopes);
                }
            }

            /// Takes what was added to the lists of `cx` since they were `at` long.
            pub(super) fn since(cx: &mut Ctx, at: &Lens) -> Lists {
                fn tail<T>(v: &mut Vec<T>, at: u32) -> Vec<T> {
                    v.split_off((at as usize).min(v.len()))
                }
                Lists {
                    $($name: tail(&mut cx.$($at).+, at.$name),)*
                    made: cx.made.since(&at.made),
                    ide: cx.ide.as_mut().map(|r| Ide {
                        refs: tail(&mut r.refs, at.ide[0]),
                        types: tail(&mut r.types, at.ide[1]),
                        scopes: tail(&mut r.scopes, at.ide[2]),
                    }),
                }
            }

            /// Adds these to the lists of `cx`, with what `children` noted at the places where they
            /// were checked.
            fn write_out(mut self, children: Vec<Node>, cx: &mut Ctx) {
                if let (Some(r), Some(ide)) = (cx.ide.as_mut(), self.ide.as_mut()) {
                    r.refs.append(&mut ide.refs);
                    r.types.append(&mut ide.types);
                    r.scopes.append(&mut ide.scopes);
                }
                cx.made.add(&self.made);
                if children.is_empty() {
                    // Most note a few things and check nothing else.
                    $(if !self.$name.is_empty() {
                        cx.$($at).+.append(&mut self.$name);
                    })*
                    return;
                }
                let mut rest = Rest {
                    $($name: self.$name.into_iter(),)*
                };
                let mut from = Lens::default();
                for c in children {
                    $(if c.at.$name != from.$name {
                        let n = (c.at.$name - from.$name) as usize;
                        cx.$($at).+.extend(rest.$name.by_ref().take(n));
                    })*
                    from = c.at;
                    c.write_out(cx);
                }
                $(if rest.$name.len() > 0 {
                    cx.$($at).+.extend(rest.$name);
                })*
            }
        }

        /// What [`Lists::write_out`] has not written yet.
        struct Rest {
            $($name: std::vec::IntoIter<$of>,)*
        }

        impl Lens {
            /// How long the lists of `cx` are now.
            pub(crate) fn now(cx: &Ctx) -> Lens {
                Lens {
                    $($name: cx.$($at).+.len() as u32,)*
                    made: cx.made.lens(),
                    ide: cx.ide.as_ref().map_or([0; 3], |r| {
                        [r.refs.len(), r.types.len(), r.scopes.len()].map(|n| n as u32)
                    }),
                }
            }

            fn of(l: &Lists) -> Lens {
                Lens {
                    $($name: l.$name.len() as u32,)*
                    made: l.made.lens(),
                    ide: l.ide.as_ref().map_or([0; 3], |r| {
                        [r.refs.len(), r.types.len(), r.scopes.len()].map(|n| n as u32)
                    }),
                }
            }

            #[inline]
            fn each(self, o: Lens, f: impl Fn(u32, u32) -> u32 + Copy) -> Lens {
                Lens {
                    $($name: f(self.$name, o.$name),)*
                    made: self.made.each(o.made, f),
                    ide: std::array::from_fn(|i| f(self.ide[i], o.ide[i])),
                }
            }
        }
    };
}

lists! {
    diags: velt_common::Diagnostic = diags;
    throw_checks: crate::throws::ThrowCheck = throw_checks;
    value_stores: crate::throws::ValueStore = fn_sites.value_stores;
    thread_local_uses: (Option<DefId>, velt_common::Span) = thread_local_uses;
    fresh_checks: crate::fresh_returns::FreshCheck = fresh_checks;
    fn_hiding: crate::fn_hiding::Event = fn_hiding;
    whole_into: crate::object_copies::whole_copies::Into = whole.into;
    copies: crate::object_copies::Copy = object_copies.copies;
    writes: crate::object_copies::Write = object_copies.writes;
    seen: (TyId, velt_common::Span, crate::object_copies::Seen) = object_copies.seen;
    in_optional: (String, TyId, velt_common::Span) = object_copies.in_optional;
    null_literals: (String, velt_common::Span) = object_copies.null_literals;
    record_writes: (TyId, velt_common::Span) = object_copies.record_writes;
    view_casts: crate::object_copies::ViewCast = object_copies.view_casts;
    frozen: crate::object_copies::Frozen = object_copies.frozen;
    defines: crate::object_copies::Define = object_copies.defines;
    left_out: crate::object_copies::Copy = object_copies.left_out.made;
    fn_values: (DefId, Vec<TyId>, velt_common::Span) = fn_values;
    part_sites: (DefId, usize, velt_common::Span) = iface_writes.part_sites;
    write_sites: (DefId, velt_common::Span) = iface_writes.write_sites;
    setterless: (u32, Option<(velt_common::Span, String)>) = iface_writes.setterless;
    closures: DefId = closure_defs;
    asked: crate::asked_facts::Asked = asked_facts;
    this_calls: crate::ctor_reads::ThisCall = ctor_this_calls;
    key_orders: (DefId, Vec<u32>) = key_orders;
    literal_orders: (velt_common::Span, Vec<u32>) = literal_orders;
    param_writes: (DefId, TyId) = param_field_writes;
    param_proxies: (DefId, TyId) = param_proxy_targets;
    catches: velt_common::Span = by_place.catches;
    catches_off: velt_common::Span = by_place.catches_off;
    super_calls: velt_common::Span = by_place.super_calls;
    frozen_elems: velt_common::Span = by_place.frozen_elems;
    late_consts: velt_common::Span = by_place.late_consts;
    loop_roots: (velt_common::Span, LocalId) = by_place.loop_roots;
    delegate_closes: (velt_common::Span, bool) = by_place.delegate_closes;
}

/// What a check notes of a place, which the passes look up by it: in the sets and maps of `Ctx` of
/// these names once the outermost check is done ([`Ctx::note_place`]).
#[derive(Clone, Default)]
pub(crate) struct Places {
    /// `Ctx::catch_spans`.
    pub catches: Vec<velt_common::Span>,
    /// `Ctx::any_off_catches`.
    pub catches_off: Vec<velt_common::Span>,
    pub super_calls: Vec<velt_common::Span>,
    pub frozen_elems: Vec<velt_common::Span>,
    pub late_consts: Vec<velt_common::Span>,
    pub loop_roots: Vec<(velt_common::Span, LocalId)>,
    pub delegate_closes: Vec<(velt_common::Span, bool)>,
}

/// What an editor reads (`ide::record`). Its display contexts are one list for all.
#[derive(Clone, Default)]
pub(super) struct Ide {
    refs: Vec<(velt_common::Span, crate::ide::record::Target)>,
    types: Vec<(velt_common::Span, TyId, u32)>,
    scopes: Vec<crate::ide::record::ScopeEntry>,
}

/// Which of what every body can find a check made.
#[derive(Clone, Default)]
pub(crate) struct Made {
    /// Of `Ctx::fn_defs`.
    pub fns: Vec<DefId>,
    /// Of `Ctx::kept_consts`.
    pub consts: Vec<DefId>,
    /// Of `ObjectState::class_values`.
    pub values: Vec<DefId>,
    /// Of the functions reported to need a return type (`recursion`).
    pub reported: Vec<DefId>,
    /// The defaults checked (`once_done`).
    pub once: Vec<OnceDone>,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) struct MadeLens {
    fns: u32,
    consts: u32,
    values: u32,
    reported: u32,
    once: u32,
}

impl MadeLens {
    #[inline]
    fn each(self, o: MadeLens, f: impl Fn(u32, u32) -> u32) -> MadeLens {
        MadeLens {
            fns: f(self.fns, o.fns),
            consts: f(self.consts, o.consts),
            values: f(self.values, o.values),
            reported: f(self.reported, o.reported),
            once: f(self.once, o.once),
        }
    }
}

impl Made {
    fn lens(&self) -> MadeLens {
        MadeLens {
            fns: self.fns.len() as u32,
            consts: self.consts.len() as u32,
            values: self.values.len() as u32,
            reported: self.reported.len() as u32,
            once: self.once.len() as u32,
        }
    }

    fn since(&mut self, at: &MadeLens) -> Made {
        fn tail<T>(v: &mut Vec<T>, at: u32) -> Vec<T> {
            v.split_off((at as usize).min(v.len()))
        }
        Made {
            fns: tail(&mut self.fns, at.fns),
            consts: tail(&mut self.consts, at.consts),
            values: tail(&mut self.values, at.values),
            reported: tail(&mut self.reported, at.reported),
            once: tail(&mut self.once, at.once),
        }
    }

    pub(super) fn add(&mut self, o: &Made) {
        self.fns.extend(&o.fns);
        self.consts.extend(&o.consts);
        self.values.extend(&o.values);
        self.reported.extend(&o.reported);
        self.once.extend(&o.once);
    }
}

impl Lens {
    /// These lengths, where the list they are of was cut to `to`.
    pub(super) fn cut(self, to: Lens) -> Lens {
        self.each(to, u32::min)
    }

    pub(super) fn plus(self, o: Lens) -> Lens {
        self.each(o, |a, b| a + b)
    }
}

/// What a check noted: nothing, as most do, or its lists. It is moved at every check of a body and
/// of what is made once per program, so it is a word.
#[derive(Clone, Default)]
pub(crate) struct Noted(Option<Box<Lists>>);

impl Noted {
    /// The lists as they are in `cx`, which are empty then.
    pub(super) fn take(cx: &mut Ctx) -> Noted {
        if Lens::now(cx) == Lens::default() {
            return Noted(None);
        }
        let mut lists = Box::<Lists>::default();
        lists.swap(cx);
        Noted(Some(lists))
    }

    /// Puts them back, for those `cx` has.
    pub(super) fn put(self, cx: &mut Ctx) {
        match self.0 {
            Some(mut lists) => lists.swap(cx),
            None => drop(Noted::take(cx)),
        }
    }

    #[cfg(test)]
    pub(super) fn of(lists: Lists) -> Noted {
        Noted(Some(Box::new(lists)))
    }

    pub(super) fn diags(&self) -> &[velt_common::Diagnostic] {
        self.0.as_ref().map_or(&[], |l| &l.diags)
    }

    pub(super) fn closures(&self) -> &[DefId] {
        self.0.as_ref().map_or(&[], |l| &l.closures)
    }

    pub(super) fn made(&self) -> Option<&Made> {
        self.0.as_ref().map(|l| &l.made)
    }

    pub(super) fn lens(&self) -> Lens {
        self.0.as_ref().map_or_else(Lens::default, |l| Lens::of(l))
    }
}

/// What was checked as one: its notes, with those of what it checked meanwhile.
#[derive(Clone)]
pub(crate) struct Node {
    pub(super) of: Of,
    /// Of its frame.
    pub(super) id: u32,
    /// How long the lists of the check around it were.
    pub(super) at: Lens,
    /// How many definitions there were when its check started, and when it ended.
    pub(super) defs: (usize, usize),
    /// How many function types were waiting for their conversion function when its check started
    /// (`expr/dynamic_fn_views.rs`).
    pub(super) views: usize,
    /// It read something whose type was not known yet (`recheck::read_open`).
    pub(super) open: bool,
    pub(super) noted: Noted,
    pub(super) children: Vec<Node>,
}

/// What a [`Node`] is of.
#[derive(Clone)]
pub(super) enum Of {
    /// A function's body.
    Body(DefId, Checked),
    /// The initializer of a module constant or static field.
    Global(DefId, Checked),
    /// Something made once per program (`recheck::made_once`).
    Once,
}

#[derive(Clone, Default)]
pub(super) struct Checked {
    /// How many bodies and constants were checked when its check started.
    pub(super) started: usize,
    /// Its result was inferred.
    pub(super) inferred: bool,
    /// Its function's name, and how many closures of it were numbered before.
    pub(super) closures: Option<(String, Option<u32>)>,
    /// The calls through `any` were known to throw (`AnyNow::live`).
    pub(super) any_live: bool,
}

impl Node {
    pub(super) fn is_empty(&self) -> bool {
        let mut own = self.noted.lens();
        own.ide = [0; 3]; // An editor's records don't count.
        self.children.is_empty() && own == Lens::default()
    }

    /// What it is of, without its notes.
    pub(super) fn bare(&self) -> Node {
        Node {
            of: self.of.clone(),
            id: self.id,
            at: self.at,
            defs: self.defs,
            views: self.views,
            open: self.open,
            noted: Noted::default(),
            children: self.children.iter().map(Node::bare).collect(),
        }
    }

    /// Adds what it noted to the lists of `cx`.
    pub(super) fn write_out(self, cx: &mut Ctx) {
        match self.noted.0 {
            Some(lists) => lists.write_out(self.children, cx),
            None => self.children.into_iter().for_each(|c| c.write_out(cx)),
        }
    }

    /// How long the lists it is written out as are.
    pub(super) fn len(&self) -> Lens {
        (self.children.iter()).fold(self.noted.lens(), |n, c| n.plus(c.len()))
    }

    /// Did it, or anything checked meanwhile, ask something (`Ctx::asked_facts`)?
    pub(super) fn asks(&self) -> bool {
        let own = |l: &Lists| !l.asked.is_empty();
        self.noted.0.as_ref().is_some_and(|l| own(l)) || self.children.iter().any(Node::asks)
    }

    /// `f` of it and all in it, in the order they were done.
    pub(super) fn each<'a>(&'a self, f: &mut dyn FnMut(&'a Node)) {
        self.children.iter().for_each(|c| c.each(f));
        f(self);
    }

    /// `f` of each diagnostic in it: its place, the index it is written out at when the node's
    /// first is at `from`, and itself. Returns the index after the last.
    pub(crate) fn written_diags(
        &self,
        from: usize,
        f: &mut dyn FnMut(Place, usize, &velt_common::Diagnostic),
    ) -> usize {
        let mut to = from;
        let mut children = self.children.iter().peekable();
        for (i, d) in self.noted.diags().iter().enumerate() {
            while let Some(c) = children.next_if(|c| c.at.diags as usize <= i) {
                to = c.written_diags(to, f);
            }
            f((self.id, i), to, d);
            to += 1;
        }
        children.fold(to, |to, c| c.written_diags(to, f))
    }

    /// `f` of each body and constant in it (itself too), with where its notes start and end when
    /// the outermost node is written out from `at` on.
    pub(super) fn places(&self, at: Lens, f: &mut dyn FnMut(&Node, Lens, Lens)) {
        let (mut before, own) = (Lens::default(), self.noted.lens());
        for c in &self.children {
            debug_assert!(c.at.cut(own) == c.at, "a check stands within the lists");
            c.places(at.plus(c.at).plus(before), f);
            before = before.plus(c.len());
        }
        f(self, at, at.plus(self.len()));
    }
}

/// Where a diagnostic is: the number of the check whose list it is in (0: none, outside every
/// body), and its place there.
pub(crate) type Place = (u32, usize);

impl Ctx<'_> {
    /// Notes places with `note`.
    pub(crate) fn note_place(&mut self, note: impl FnOnce(&mut Places)) {
        note(&mut self.by_place);
        if self.rechecks.is_empty() {
            self.places_done();
        }
    }

    /// The places noted go where the passes look them up.
    pub(super) fn places_done(&mut self) {
        let p = std::mem::take(&mut self.by_place);
        self.catch_spans.extend(p.catches);
        self.any_off_catches.extend(p.catches_off);
        self.super_calls.extend(p.super_calls);
        self.frozen_elems.extend(p.frozen_elems);
        self.late_consts.extend(p.late_consts);
        self.loop_roots.extend(p.loop_roots);
        self.delegate_closes.extend(p.delegate_closes);
    }

    /// Every diagnostic so far, with its place: those of the check that runs, of the ones around
    /// it, and of what they checked meanwhile.
    pub(crate) fn placed_diags(&self) -> Vec<(Place, &velt_common::Diagnostic)> {
        fn add<'a>(
            out: &mut Vec<(Place, &'a velt_common::Diagnostic)>,
            id: u32,
            list: &'a [velt_common::Diagnostic],
        ) {
            out.extend(list.iter().enumerate().map(|(i, d)| ((id, i), d)));
        }
        let (mut out, mut id) = (vec![], 0);
        for f in &self.rechecks {
            add(&mut out, id, f.saved.diags());
            id = f.id;
            for c in &f.children {
                c.each(&mut |n| add(&mut out, n.id, n.noted.diags()));
            }
        }
        add(&mut out, id, &self.diags);
        out
    }

    /// [`Self::placed_diags`] without the places.
    pub(crate) fn all_diags(&self) -> impl Iterator<Item = &velt_common::Diagnostic> {
        self.placed_diags().into_iter().map(|(_, d)| d)
    }

    /// Where the next diagnostic goes.
    pub(crate) fn next_place(&self) -> Place {
        (self.rechecks.last().map_or(0, |f| f.id), self.diags.len())
    }
}
