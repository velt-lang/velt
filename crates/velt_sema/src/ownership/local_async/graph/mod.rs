//! The value-flow graph of [`super`]: which closure literals, locals and return values a value
//! may come from, where it goes, and which values reach a thread boundary.
//!
//! Nodes are closure literals, locals (parameters and captures included) and the return value
//! of each function. An edge `n ← m` says that values of `m` may flow into `n`: an initializer
//! or assignment, an argument into the parameter of a direct call, a returned value into the
//! function's return, a call's result out of it, and a captured variable into the closure's
//! capture local. Values whose origin the graph does not follow (a field or element read, the
//! result of a call through a function value, a pattern binding) are *unknown*: when one
//! crosses, its type is a root of the type-based part (`super::types`).
//!
//! A call through a function value, an interface method or an overridden method is not a
//! boundary (#2726): the call runs on this task, and a callee that keeps an argument keeps it
//! in the heap, so the argument is *stored* like a value written into a field, and the heap rule
//! decides whether it crosses. A callee that runs a kept callback on another thread does so
//! through one of the boundaries here, whose run-time transfer copies what is still shared.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo};
use crate::hir::{
    Block, Def, DefId, Expr, ExprKind as E, FnDef, LocalId, Stmt, StmtKind as S, TyId,
};

mod any_stores;
mod bind;
mod call;
mod dynamic;
mod fields;
mod fn_fields;
mod intrinsic;
mod outside;
mod records;
mod spawned;
mod twins;
mod untyped;
mod wire;

use super::call_sites::{Held, Indirect};
pub(super) use super::why::{Boundary, Home, Why};
pub(super) use dynamic::untraced_input;
pub(super) use dynamic::{inspects_only, is_param, DynConv};
pub(super) use fields::{field_key, untraced_field, untraced_value, AnyStore, FieldKey, Read};
pub(super) use fn_fields::{finish as finish_fn_fields, fn_field_key, FnFields};
pub(super) use untyped::UntypedCall;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Node {
    /// The closure literal `def` (its value where it is created).
    Lit(DefId),
    Local(DefId, LocalId),
    /// What function `def` returns.
    Ret(DefId),
    /// Argument `1` of the call through a function value numbered `0` (`Graph::indirect`).
    Arg(u32, u32),
    /// Argument `1` of the call of an `any` numbered `0` (`Graph::untyped_calls`).
    UntypedArg(u32, u32),
    /// The value called, or the receiver, in the call of an `any` numbered `0`.
    UntypedCallee(u32),
    /// What the program stores in the fields of dynamic type (`any`, `unknown`) of one
    /// [`FieldKey`], entry `0` of `Graph::dyn_fields`.
    DynField(u32),
    /// What the program stores in the fields of a function type of one [`FieldKey`]
    /// ([`FnFields`]).
    FnField(u32),
    /// The value stored in a member of an `any`, entry `0` of `Graph::any_stores`.
    AnyStore(u32),
    /// The module constant or variable `def`, of a dynamic type.
    Global(DefId),
    /// Local `1` of a block in the initializer of module constant `0`.
    ConstLocal(DefId, LocalId),
    /// Argument `1` of the dispatched call numbered `0` (`Graph::dispatched_calls`).
    DArg(u32, u32),
    /// The function value called by the call through a function value numbered `0`.
    Callee(u32),
    /// The value made a dynamic one (`any`, `unknown`, `object`, `Function`) by the conversion
    /// numbered `0` (`Graph::dynamic`): it passes through to where the converted value goes.
    Dyn(u32),
    /// The value matched by the `match` numbered `0` (`Graph::scrutinees`), when it isn't a
    /// local: its bindings take its values (#2893).
    Scrut(u32),
    /// A value of a dynamic type taken as another (`u as any`), numbered by the node.
    Conv(u32),
    /// The value the `transfer` numbered `0` settles a promise with (`Graph::settles`): it
    /// crosses once the function holding the `transfer` may run off its task.
    Settle(u32),
}

/// A `transfer` settling a promise from another task (std's `resolve` off the promise's home):
/// its value's node, the function it is in, and why its value crosses once that function may
/// run off its task ([`super::settles`]).
#[derive(Clone, Copy)]
pub(super) struct Settle {
    pub node: usize,
    pub owner: DefId,
    pub why: Why,
    /// The promise is rejected with it.
    pub rejects: bool,
}

/// A dispatched call: the methods it may reach, the argument node at each position after the
/// receiver, and the call's span and whose code it is in.
pub(super) type Dispatched = (Vec<DefId>, Vec<Option<usize>>, Span, Home);

/// Node flags.
pub(super) const CROSSES: u8 = 1;
pub(super) const STORED: u8 = 4;

/// The call passing an argument into a parameter: its span, and whose code it is in.
pub(super) type Site = Option<(Span, Home)>;

#[derive(Default)]
pub(super) struct Graph {
    /// A growing recursive instantiation made the check fall back to the generic type.
    pub recursive_limit: std::cell::Cell<Option<DefId>>,
    /// The program's named functions used as values in its function bodies, each with
    /// where it goes ([`super::module_installs`]).
    pub named: Vec<(DefId, To)>,
    /// The constants whose values are being followed (`Walk::global`).
    consts: Vec<DefId>,
    pub ids: FxHashMap<Node, usize>,
    pub nodes: Vec<Node>,
    pub tys: Vec<TyId>,
    /// Per node: the nodes whose values flow into it, each with the call passing them (an
    /// argument flowing into a parameter: the call's span and whose code it is in).
    pub srcs: Vec<Vec<(usize, Site)>>,
    /// Per node: may it hold a value of unknown origin?
    pub unknown: Vec<bool>,
    /// The variables of the `catch` clauses: each holds what the program threw.
    pub caught: rustc_hash::FxHashSet<usize>,
    /// Per node: the types of the values of unknown origin flowing into it, as written where
    /// they flow in (a generic parameter's node gets its callers' concrete types).
    pub inflows: Vec<Vec<(TyId, Site)>>,
    /// Calls through a function value: the callee's type, the argument nodes, and the call
    /// (span, in a library). A closure whose parameter crosses makes the matching argument cross.
    pub indirect: Vec<Indirect>,
    /// The type arguments of every direct call of each generic function, with the function
    /// making the call (its own generic parameters may appear in them).
    pub insts: FxHashMap<DefId, Vec<(DefId, Vec<TyId>)>>,
    /// Calls of generic function values, for their closures' instantiations.
    pub dyn_calls: super::generic_closures::DynCalls,
    /// The function creating each closure literal.
    pub parent: FxHashMap<DefId, DefId>,
    /// Where values go that the edges don't show (`super::call_sites::held_in_locals`).
    pub held: Held,
    /// Nodes whose values reach a flag's sink directly.
    pub seeds: Vec<(usize, u8, Option<Why>)>,
    /// Values of unknown origin that cross.
    pub roots: Vec<(TyId, Why)>,
    /// Calls of a value of type `any` ([`UntypedCall`]).
    pub untyped_calls: Vec<UntypedCall>,
    /// The [`Node::DynField`] of each field of a dynamic type the program stores in ([`FieldKey`]).
    pub dyn_fields: FxHashMap<FieldKey, usize>,
    /// Parameters of std's that most programs have and few give anything: where the graph shows no
    /// call, nothing is given. That of `Error`'s setter of `cause` (`fields::Walk::cause_set`): a call
    /// by the table or through an `any` makes its argument cross when the parameter does
    /// (`call_sites::crossing_params`, `untyped_calls`), and one through a record is counted in
    /// `record_views`, as are those of the writes to a view (`fields::Walk::view_write`).
    pub counted: FxHashSet<usize>,
    /// The first of those, where the program has it.
    pub cause_param: Option<usize>,
    /// The program writes to a record that is a view of an object: lowering calls std's code for it.
    pub writes_views: bool,
    /// The values written to records, each of which may be a view of an object (`record_views`).
    pub view_stores: Vec<usize>,
    /// Those that may be in a field of an object, as the program may view one as a record.
    pub view_values: Vec<usize>,
    /// The program calls a function of std that may copy what an object holds into a record.
    pub fills_records: bool,
    /// The fields of a function type ([`Node::FnField`]).
    pub fn_fields: FnFields,
    getters: fn_fields::Getters,
    /// Closure sources by field, shared by propagation and reporting.
    pub elements: super::elements::Elements,
    /// Nodes that a value of a dynamic type flows into from std's generic code, which has it from
    /// where the graph shows no path (`super::from_std`).
    pub std_given: FxHashSet<usize>,
    /// The results of callbacks, each with the node std gives it to (`xs.map((x) => x.a)`).
    pub returned_to: FxHashMap<usize, usize>,
    /// Parameters of callbacks that get a part of a container's elements (`[k, x]` of
    /// `Object.entries(o).map(…)`), with an edge from the container.
    pub parts: FxHashSet<usize>,
    /// The fields of a dynamic type that std's generic code fills in the objects it gives
    /// (`super::from_std`), each with whether it is an error a promise rejected with.
    pub std_fields: FxHashMap<(DefId, u32), bool>,
    /// Per node of std's code that a value of unknown origin flows into: the fields of variables it is
    /// read from (`attributes.value`: the variable's node and the field's); none where something else
    /// is too.
    pub std_reads: FxHashMap<usize, Option<Vec<(usize, usize)>>>,
    /// The stores in a member of an `any` (`x.key = v`).
    pub any_stores: Vec<AnyStore>,
    /// Per node, for what the program stores in a field of a dynamic type (`fields`): may a value
    /// the graph can't trace flow in (`fields::Walk::trace`)?
    pub opaque: Vec<bool>,
    /// The nodes the program gives such a value: in which function, and its type there.
    pub origins: FxHashMap<usize, FxHashSet<(DefId, TyId)>>,
    /// The same, for a value std's own code gives on (to a callback of the program's).
    pub std_opaque: Vec<bool>,
    /// The keys an object has beside its type's are spread into a record (`Intrinsic::SpreadExtra`).
    pub spreads_extra: bool,
    /// The nodes a value of unknown origin flows into that is no object literal without a spread
    /// (`{ ...o }` has the other keys of `o`).
    pub not_literal: FxHashSet<usize>,
    /// Per node: the elements of containers of dynamic values that flow in (`fields::Read`).
    pub reads: FxHashMap<usize, Vec<Read>>,
    /// Of these, the parameters of callbacks, which std's calls give the elements.
    pub given: FxHashSet<usize>,
    /// Named functions used as values (called through function values too), each with its type
    /// where it is used (the instantiation of a generic one).
    pub fn_values: Vec<(DefId, TyId)>,
    /// Virtual, interface and bounded method calls: the methods each may reach, its argument nodes
    /// by position (none for the receiver), and the call (span, whose code). A method's
    /// parameter that crosses makes the matching argument cross ([`super::crossing_params`]).
    pub dispatched_calls: Vec<Dispatched>,
    /// Values of unknown origin, outside std, of a type that mentions a type parameter, that cross
    /// where they are read: the function, the type and why (resolved like `wild` locals).
    pub generic_roots: Vec<(DefId, TyId, Why)>,
    /// The type arguments of every `new` or literal of each generic class or struct, with the
    /// function making it.
    pub news: FxHashMap<DefId, Vec<(DefId, Vec<TyId>)>>,
    /// The methods a virtual, interface or bounded call may reach (sorted): what such a method's
    /// type parameters are isn't known from its direct calls alone.
    pub dispatched: Vec<DefId>,
    /// Locals and results outside std whose type mentions a type parameter (in node order, so sorted). One that
    /// crosses carries what its type has in each instantiation of its function
    /// (`super::instances`), or any closure where no instantiation is known.
    pub wild: Vec<usize>,
    /// The `wild` nodes a value from std flows into directly (in node order, so sorted): resolved
    /// like values of unknown origin.
    pub std_fed: Vec<usize>,
    /// Values of the program's generic types flowing straight into a std node (`Promise.resolve(gs[0])`),
    /// by that node: the program function and the type, resolved through its instantiations when
    /// the node crosses.
    pub std_inflows: FxHashMap<usize, Vec<(DefId, TyId, Site)>>,
    /// The entries of `inflows` and `std_inflows` (with the function), for a node with thousands.
    pub inflows_seen: FxHashSet<(usize, Option<DefId>, TyId, Site)>,
    /// Per closure literal node: its capture locals' nodes.
    pub captures: FxHashMap<usize, Vec<usize>>,
    /// The conversions into a dynamic type ([`Node::Dyn`]): every value the program makes a dynamic
    /// one. A crossing value of a dynamic type (`keepAndSpawn<unknown>(job)`) may hold any of them
    /// (#2865), and nothing else.
    pub dynamic: Vec<DynConv>,
    /// The types the program's own code converts dynamic values to (`super::carries`).
    pub from_any: FxHashSet<TyId>,
    /// How many [`Node::Scrut`] nodes there are.
    pub scrutinees: u32,
    /// A [`Node::Dyn`] whose input is a call through a function value, with that call's
    /// [`Node::Callee`]: the dynamic result comes from the function, which crosses with it
    /// (`() => Job` called through a `() => unknown`).
    pub dyn_callee: FxHashMap<usize, Vec<usize>>,
    /// Nodes that a call through a function value's result flows into, with that call's
    /// [`Node::Callee`] (`const v = await f()`), for [`Graph::dyn_callee`].
    pub call_results: FxHashMap<usize, Vec<usize>>,
    /// Per node: does something flow into it that the graph can't trace
    /// ([`dynamic::untraced_nodes`])?
    pub untraced: Vec<bool>,
    /// The calls through function values (`Graph::indirect`), by the type called through, in the
    /// order the types first appear.
    pub indirect_by_ty: Vec<(TyId, Vec<usize>)>,
    /// Per call through a function value (`Graph::indirect`): is its callee traced, so that its
    /// arguments flow into the parameters of the closures it may reach (`wire`, #2952)?
    pub wired: Vec<bool>,
    /// Per node: a parameter of a closure that a call the graph doesn't wire may reach, of
    /// unknown origin whatever the wired calls pass it (`wire`).
    pub forced: Vec<bool>,
    /// The closures of std bodies the graph skips, which never run (`build`): each stays on its
    /// task, as one the graph shows staying there does.
    pub skipped: Vec<DefId>,
    /// The `transfer`s that settle a promise ([`Node::Settle`]), in order.
    pub settles: Vec<Settle>,
    /// The functions calling each function by name, once per call.
    pub callers: FxHashMap<DefId, Vec<DefId>>,
    /// The functions a `spawn` calls by name: each runs on the new task.
    pub spawned_calls: Vec<DefId>,
    /// User functions that spawn a literal directly.
    pub spawn_parents: Vec<DefId>,
}

impl Graph {
    fn node(&mut self, n: Node, ty: TyId) -> usize {
        if let Some(&i) = self.ids.get(&n) {
            return i;
        }
        let i = self.nodes.len();
        self.ids.insert(n, i);
        self.nodes.push(n);
        self.tys.push(ty);
        self.srcs.push(vec![]);
        self.unknown.push(false);
        self.opaque.push(false);
        self.std_opaque.push(false);
        self.inflows.push(vec![]);
        i
    }
}

impl Graph {
    /// A node, made once the graph is built, for a value it can't trace.
    pub(super) fn untraced_node(&mut self, ty: TyId) -> usize {
        let n = self.node(Node::Conv(self.nodes.len() as u32), ty);
        self.unknown[n] = true;
        self.opaque[n] = true;
        self.untraced.push(false);
        n
    }
}

/// Where a value goes.
#[derive(Clone, Copy)]
pub(super) enum To {
    /// Used here (read, compared, called, borrowed, matched): nowhere the graph follows.
    Drop,
    /// Into a node, passed by the call at the span (an argument), if any.
    Node(usize, Site),
    /// Into a sink: a boundary (`CROSSES`) or the heap (`STORED`), where an unknown callee
    /// (a call through a function value or an interface) may keep it too.
    Flag(u8, Option<Why>),
}

const STORE: To = To::Flag(STORED, None);

/// The graph of every checked function body.
pub(super) fn build(cx: &Ctx) -> Graph {
    let mut g = Graph::default();
    let dead = super::rest_branches::dead_closures(cx);
    let twins = twins::only_for_twins(cx);
    for i in 0..cx.defs.len() {
        velt_common::give_up::point();
        let d = DefId(i as u32);
        if dead.contains(&d) {
            g.skipped.push(d);
            continue;
        }
        // In a check by units, std's code the program has (`lazy_std::walks`), asked before
        // the definition is read: reading decodes it.
        if !crate::body::lazy_std::walks(cx, d) {
            continue;
        }
        let Some(Def::Fn(f)) = &cx.defs[i] else {
            continue;
        };
        let Some(info) = cx.try_fn(d) else {
            continue;
        };
        if info.state != BodyState::Done {
            continue;
        }
        let home = Home::of(cx, info.module);
        let std = cx.scopes[info.module].is_std;
        // A std body that isn't live never runs (`body::lazy_std::is_live`): one checked with its
        // module, which no live code calls, would otherwise feed the graph values nothing makes
        // (#2952: the settlers of a `runExecutor` no `new Promise` reaches).
        if std && (twins.contains(&d) || !crate::body::lazy_std::is_live(cx, d)) {
            if info.kind == crate::defs::FnKind::Closure {
                g.skipped.push(d);
            }
            continue;
        }
        let mut w = Walk {
            cx,
            g: &mut g,
            d,
            f,
            home,
            std,
            no_rest: !dead.is_empty(),
        };
        let ret = w.ret_node(d);
        // What an async function returns is kept in its promise, in the heap, where a value of
        // unknown origin may be read back (`await g()` through a `() => Promise<unknown>`).
        if f.is_async {
            w.g.seeds.push((ret, STORED, None));
        }
        if std && crate::names_cause::is_setter(cx, d) {
            w.cause_set();
        }
        if std && super::record_views::is_write(&f.name) {
            w.view_write();
        }
        w.block(&f.body.block, To::Node(ret, None));
    }
    outside::shares(cx, &mut g);
    super::unknown_callees::mark(cx, &mut g);
    super::call_sites::named_outside_bodies(cx, &mut g.held.referenced, &mut g.insts, &mut g.news);
    let getters = std::mem::take(&mut g.getters);
    for (key, to) in getters.reads {
        if let Some(&n) = getters.results.get(&key) {
            g.connect(n, to);
        }
    }
    dynamic::finish(cx, &mut g);
    g.dyn_calls.finish(cx);
    g
}

struct Walk<'a, 'm> {
    cx: &'a Ctx<'m>,
    g: &'a mut Graph,
    d: DefId,
    f: &'a FnDef,
    home: Home,
    /// Is this function in std (`Graph::generic_roots` leaves std out)?
    std: bool,
    /// No function hides parameters (`super::rest_branches`).
    no_rest: bool,
}

impl Walk<'_, '_> {
    /// Local `l`, of type `ty`: of this function's body, or of the initializer of the constant that
    /// is being followed ([`Self::global`]). Its blocks (a `Record` made inside a literal) number
    /// their locals on their own: they are neither this function's nor in its table.
    fn local(&mut self, l: LocalId, ty: TyId) -> usize {
        match self.g.consts.last() {
            Some(&c) => self.g.node(Node::ConstLocal(c, l), ty),
            None => {
                let ty = self.f.body.locals[l.0 as usize].ty;
                self.g.node(Node::Local(self.d, l), ty)
            }
        }
    }

    fn ret_node(&mut self, d: DefId) -> usize {
        let ty = match &self.cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => f.ret,
            _ => self.cx.ty.unit,
        };
        self.g.node(Node::Ret(d), ty)
    }

    fn why(&self, span: Span, boundary: Boundary) -> Option<Why> {
        Some(Why {
            span,
            boundary,
            library: self.home.library(),
            std: self.home == Home::Std,
            in_library: false,
            via: None,
            depth: 0,
            in_value: false,
            made_dyn: None,
            field: None,
            given: None,
            error: false,
        })
    }

    /// Values of node `n` go to `to`.
    fn connect(&mut self, n: usize, to: To) {
        self.g.connect(n, to);
    }
}

impl Graph {
    fn connect(&mut self, n: usize, to: To) {
        match to {
            To::Drop => self.held.escapes.push(n),
            To::Node(m, site) => self.srcs[m].push((n, site)),
            To::Flag(f, why) => self.seeds.push((n, f, why)),
        }
    }
}

impl Walk<'_, '_> {
    /// The value of `e` has an origin the graph does not follow.
    fn unknown(&mut self, e: &Expr, to: To) {
        match to {
            To::Node(m, site) => {
                self.g.unknown[m] = true;
                if self.std {
                    let of = match &e.kind {
                        E::Field { base, .. } => match base.kind {
                            E::Local(l, _) => Some(self.local(l, base.ty)),
                            _ => None,
                        },
                        _ => None,
                    };
                    let field = of.zip(self.dyn_place(e));
                    let of = self.g.std_reads.entry(m).or_insert_with(|| Some(vec![]));
                    match (field, &mut *of) {
                        (Some(n), Some(fields)) => fields.push(n),
                        _ => *of = None,
                    }
                }
                self.note_record(m, e);
                if !self.literal(e) {
                    self.g.not_literal.insert(m);
                }
                self.trace_fn(e, m);
                // An element of a container is what was put in it, of whatever type.
                let read = self.trace(e, m);
                if !read && self.g.inflows_seen.insert((m, None, e.ty, site)) {
                    self.g.inflows[m].push((e.ty, site));
                }
                // A value of the program's generic type flowing straight into std: std's nodes
                // don't resolve the program's type parameters (#2768).
                let into_std = super::unknown_callees::std_node(self.cx, self.g, m);
                if into_std
                    && !self.std
                    && super::types::mentions_param(self.cx, e.ty)
                    && self.g.inflows_seen.insert((m, Some(self.d), e.ty, site))
                {
                    (self.g.std_inflows.entry(m).or_default()).push((self.d, e.ty, site));
                }
            }
            To::Flag(CROSSES, Some(why)) => {
                self.g.roots.push((e.ty, why));
                // A value of a generic type that crosses where it is made, with no local in
                // between (`spawn(gs[0]())`, a field, a call's result), is resolved like a local of
                // that type.
                if !self.std && super::types::mentions_param(self.cx, e.ty) {
                    self.g.generic_roots.push((self.d, e.ty, why));
                }
            }
            _ => {}
        }
    }

    fn block(&mut self, b: &Block, to: To) {
        for s in &b.stmts {
            self.stmt(s);
        }
        if let Some(v) = &b.value {
            self.value(v, to);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let { local, init } => {
                if let Some(init) = init {
                    let n = self.local(*local, init.ty);
                    self.value(init, To::Node(n, None));
                }
            }
            S::LetPat { pat, init } => {
                self.value(init, To::Drop);
                self.bind(pat);
                self.bound_getter(pat, init);
            }
            S::Expr(e) => self.value(e, To::Drop),
            S::Return(e) => {
                if let Some(e) = e {
                    let n = self.ret_node(self.d);
                    self.value(e, To::Node(n, None));
                }
            }
            S::If { cond, then, els } => {
                self.value(cond, To::Drop);
                self.block(then, To::Drop);
                if let Some(b) = els {
                    self.block(b, To::Drop);
                }
            }
            S::While {
                cond, body, step, ..
            } => {
                self.value(cond, To::Drop);
                self.block(body, To::Drop);
                if let Some(s) = step {
                    self.value(s, To::Drop);
                }
            }
            S::ForOf {
                binding,
                iter,
                body,
                ..
            } => {
                self.value(iter, To::Drop);
                self.bind(binding);
                self.block(body, To::Drop);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body, To::Drop);
                if let Some((l, b)) = catch {
                    if let Some(l) = l {
                        let unit = self.cx.ty.unit;
                        let n = self.local(*l, unit);
                        self.g.unknown[n] = true;
                        self.g.fn_fields.binds_part(n);
                        self.g.opaque[n] = true;
                        self.g.caught.insert(n);
                    }
                    self.block(b, To::Drop);
                }
                if let Some(b) = finally {
                    self.block(b, To::Drop);
                }
            }
            S::Break(_) | S::Continue(_) => {}
            S::Block(b) => self.block(b, To::Drop),
        }
    }

    /// Pattern bindings hold parts of a value: an origin the graph does not follow.
    fn value(&mut self, e: &Expr, to: To) {
        match &e.kind {
            E::Local(l, _) => {
                let n = self.local(*l, e.ty);
                self.connect(n, to);
            }
            E::Closure(c) => self.closure(*c, e.ty, to),
            E::If { cond, els, .. } if self.no_rest && super::rest_branches::tests_rest(cond) => {
                self.value(els, to)
            }
            E::If { cond, then, els } => {
                self.value(cond, To::Drop);
                self.value(then, to);
                self.value(els, to);
            }
            E::Block(b) => self.block(b, to),
            E::Match { scrutinee, arms } => {
                let from = Some(self.matched(scrutinee));
                for a in arms {
                    self.bind_from(&a.pat, from, from);
                    if let Some(g) = &a.guard {
                        self.value(g, To::Drop);
                    }
                    self.value(&a.body, to);
                }
            }
            // A generic function value converted to another type may be called where the walk
            // doesn't see it (`super::generic_closures`).
            E::Cast(x) | E::Upcast(x) | E::Downcast(x) => {
                self.g.dyn_calls.escape(self.cx, x.ty, false);
                self.seen_as(x, e.ty);
                self.value(x, to)
            }
            // A value made a dynamic one (`any`, `unknown`, `object`): a dynamic call may reach
            // what it holds (`super::generic_closures`). A generic function value's own `ToDyn`
            // (its interface) is no conversion.
            E::ToDyn { expr: x, .. } => {
                self.literal_getters(e.ty, x);
                if !super::types::mentions_dynamic(self.cx, e.ty) {
                    return self.value(x, to);
                }
                self.g.dyn_calls.escape(self.cx, x.ty, true);
                // Only into a dynamic type itself: an interface whose type arguments mention one
                // (`AsyncIterator<T, unknown>`) doesn't make the value a dynamic one. Nor does a
                // function's conversion, unless it makes what the function returns dynamic
                // (`() => Job` as `() => unknown`): then the function value is what is made dynamic.
                let returns = super::types::returns_newly_dynamic(self.cx, x.ty, e.ty);
                if !returns && !super::types::is_dynamic(self.cx, e.ty) {
                    return self.value(x, to);
                }
                self.made_dynamic(x, e.span, Some(e.ty), to);
            }
            E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::Await(x)
            | E::UnwrapVariant { expr: x, .. } => self.value(x, to),
            E::Logical { lhs, rhs, .. } => {
                self.value(lhs, to);
                self.value(rhs, to);
            }
            E::Call { callee, args } => self.call(e, callee, args, to),
            E::New {
                def,
                type_args,
                args,
            } => {
                // Every object of a generic class is made here: its instantiations.
                if !type_args.is_empty() {
                    let site = (self.d, type_args.to_vec());
                    self.g.news.entry(*def).or_default().push(site);
                }
                let ctor = match &self.cx.info[def.0 as usize] {
                    DefInfo::Adt(a) => a.ctor,
                    _ => None,
                };
                self.pass_to_params(ctor, args, e.span);
                self.unknown(e, to);
            }
            E::AdtLit {
                def,
                type_args,
                fields: xs,
                ..
            } => {
                if !type_args.is_empty() {
                    let site = (self.d, type_args.to_vec());
                    self.g.news.entry(*def).or_default().push(site);
                }
                for (i, x) in xs.iter().enumerate() {
                    let i = i as u32;
                    let n = self.dyn_field(*def, i).or_else(|| self.fn_field(*def, i));
                    if n.is_none() && !self.std {
                        self.untraced_literal_field(*def, i);
                    }
                    self.store_in(n, x);
                }
                self.unknown(e, to);
            }
            E::ArrayLit(xs) | E::Tuple(xs) | E::Variant { args: xs, .. } => {
                for x in xs {
                    self.value(x, STORE);
                }
                self.unknown(e, to);
            }
            E::Assign { place, value } => {
                match &place.kind {
                    E::Local(l, _) => {
                        let n = self.local(*l, place.ty);
                        self.value(value, To::Node(n, None));
                    }
                    _ => {
                        self.value(place, To::Drop);
                        self.store(place, value);
                    }
                }
                self.unknown(e, to);
            }
            E::CompoundAssign { place, value, .. } => {
                self.value(place, To::Drop);
                self.value(value, To::Drop);
                self.unknown(e, to);
            }
            E::Field { base, .. } => {
                self.value(base, To::Drop);
                let to = self.field_argument(e, to);
                self.unknown(e, to);
            }
            E::Index { base, index, .. } => {
                self.value(base, To::Drop);
                self.value(index, To::Drop);
                self.unknown(e, to);
            }
            E::Unary { expr, .. } => {
                self.value(expr, To::Drop);
                self.unknown(e, to);
            }
            E::Binary { lhs, rhs, .. } => {
                self.value(lhs, To::Drop);
                self.value(rhs, To::Drop);
                self.unknown(e, to);
            }
            // A thrown value may be caught as an `unknown` anywhere up the calls (`catch (e)`, a
            // rejected promise's `catch`): made a dynamic value (#2865).
            E::Throw(x) if dynamic::uncaught(self.cx, self.d) => self.value(x, To::Drop),
            E::Throw(x) => self.made_dynamic(
                crate::throws::common::thrown(self.cx, x),
                e.span,
                None,
                STORE,
            ),
            // A `ConstArray`'s elements are literals, which flow nowhere (as an `ArrayLit`'s).
            E::FnRef(d, targs) => {
                self.g.fn_values.push((*d, e.ty));
                self.g.held.referenced.insert(*d);
                if !self.std {
                    self.g.named.push((*d, to));
                }
                // A generic function used as a value is one more instantiation of it.
                if !targs.is_empty() {
                    let site = (self.d, targs.clone());
                    self.g.insts.entry(*d).or_default().push(site);
                }
                self.unknown(e, to)
            }
            E::Global(d) => self.global(e, *d, to),
            E::Lit(_) | E::ConstArray(_) => self.unknown(e, to),
        }
    }

    /// A closure literal: its captured variables flow into its capture locals.
    fn closure(&mut self, c: DefId, ty: TyId, to: To) {
        self.g.parent.insert(c, self.d);
        let n = self.g.node(Node::Lit(c), ty);
        if !self.g.captures.contains_key(&n) {
            let mut inner = vec![];
            if let Some(Def::Fn(cf)) = &self.cx.defs[c.0 as usize] {
                for cap in &cf.captures {
                    let cty = cf.body.locals[cap.inner.0 as usize].ty;
                    let i = self.g.node(Node::Local(c, cap.inner), cty);
                    let o = self.local(cap.outer, cty);
                    self.g.srcs[i].push((o, None));
                    // And back: what the closure assigns to the captured variable is the
                    // outer variable's value too (`set = () => { u = job; }`, #2893).
                    self.g.srcs[o].push((i, None));
                    inner.push(i);
                }
            }
            self.g.captures.insert(n, inner);
        }
        self.connect(n, to);
    }
}
