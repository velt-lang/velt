//! Dispatch groups: functions that are called through one dynamic entry must agree on their
//! error type (it is part of the ABI: a throwing function returns `Result<ret, E>`). A group is
//! an interface method slot with its default and every implementation, and a class vtable slot
//! with the base method and every override (linked when a method is in both). A method slot of
//! an interface whose values convert to another (`synth_ifaces` upcasts) is in the group of the
//! other's method of that name: the target's table holds the same implementations, made only
//! after this inference (`Ctx::upcast_tables`); so are the getter and setter slots of a field.
//!
//! A group's error type is the interface method's (or the base method's) `throws` clause when
//! written — the implementations may throw only what it allows — else the union of what the
//! members throw (inferred). For an interface method or a base class method returning a promise
//! it is what the promises reject with (implemented by async methods), as for async functions.
//! An inferred group error type cannot mention type parameters (every member would see them
//! differently). A generator method is no member: calling it only creates the generator and
//! never throws (its error type is the `E` of its result, `Iterator<T, E>`), so it neither adds
//! to nor takes the group's error type. A written bound on a generic interface's method may
//! mention the interface's own parameters (`next(): IteratorResult<T> throws E` in
//! `Iterator<T, E>`): each member then sees it with the interface arguments of its
//! implementation ([`member_bound`]), and a call through an interface value with that value's
//! arguments; vtable entries of different instantiations never mix, because each
//! `Iterator<T, E>` instantiation has its own vtable.

use rustc_hash::FxHashMap;

use velt_common::Diagnostic;

use crate::ctx::Ctx;
use crate::defs::{DeclaredThrows, DefInfo};
use crate::hir::{DefId, ImplDef, TyId};

mod gain;

/// A node of the union-find: a function, or an interface method slot.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Node {
    Def(DefId),
    Slot(DefId, u32),
}

/// A written `throws` that bounds a group, and where it comes from (for messages).
#[derive(Clone, Debug)]
pub(crate) struct GroupBound {
    pub decl: DeclaredThrows,
    /// "`I.m`" / "`Base.m`".
    pub owner: String,
    /// The interface whose method declares it (its type parameters are the ones `decl` may
    /// mention); `None` for a base class method.
    pub iface: Option<DefId>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Group {
    pub members: Vec<DefId>,
    pub bound: Option<GroupBound>,
    /// It holds an interface method or a vtable slot returning a promise: its error type is
    /// what the promises reject with, and calling an entry never throws (async members; a
    /// synchronous member may only forward to an async one).
    pub promise: bool,
    /// The method every member implements or overrides (for messages).
    pub owner: Option<GroupOwner>,
}

/// The interface method or base class method of a group.
#[derive(Clone, Debug)]
pub(crate) struct GroupOwner {
    /// `I.m` / `Base.m`.
    pub name: String,
    pub interface: bool,
    /// Its return type as declared (a type parameter for `get(): T`).
    pub ret: TyId,
}

/// Every dispatch group of the program.
#[derive(Clone, Debug, Default)]
pub(crate) struct Groups {
    of: FxHashMap<DefId, usize>,
    slots: FxHashMap<(DefId, u32), usize>,
    pub list: Vec<Group>,
    /// Each vtable entry that replaces another one: its slot, the overridden method and the
    /// override.
    pub overrides: Vec<(u32, DefId, DefId)>,
    known: Known,
}

/// How much of the program the groups were made of ([`gain`]).
#[derive(Clone, Debug, Default)]
struct Known {
    defs: usize,
    impls: usize,
    /// The implementations whose methods are in the groups.
    joined: rustc_hash::FxHashSet<u32>,
}

impl Groups {
    /// The group of function `d`, if it is dispatched dynamically.
    pub fn group_of(&self, d: DefId) -> Option<usize> {
        self.of.get(&d).copied()
    }

    /// Does `d` belong to a promise group (see [`Group::promise`])?
    pub fn in_promise_group(&self, d: DefId) -> bool {
        self.group_of(d).is_some_and(|g| self.list[g].promise)
    }

    /// The group of interface method `slot` of `iface`.
    pub fn slot_group(&self, iface: DefId, slot: u32) -> Option<usize> {
        self.slots.get(&(iface, slot)).copied()
    }
}

struct UnionFind {
    ids: FxHashMap<Node, usize>,
    nodes: Vec<Node>,
    parent: Vec<usize>,
}

impl UnionFind {
    fn id(&mut self, n: Node) -> usize {
        if let Some(&i) = self.ids.get(&n) {
            return i;
        }
        let i = self.nodes.len();
        self.ids.insert(n, i);
        self.nodes.push(n);
        self.parent.push(i);
        i
    }

    fn find(&mut self, mut i: usize) -> usize {
        while self.parent[i] != i {
            self.parent[i] = self.parent[self.parent[i]];
            i = self.parent[i];
        }
        i
    }

    fn union(&mut self, a: Node, b: Node) {
        let (a, b) = (self.id(a), self.id(b));
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

/// Build the groups; reports conflicting or generic bounds.
pub(crate) fn build(cx: &mut Ctx) -> Groups {
    crate::check_work::add_group_build();
    let mut uf = UnionFind {
        ids: FxHashMap::default(),
        nodes: vec![],
        parent: vec![],
    };
    let mut bounds: Vec<(Node, GroupBound)> = vec![];
    link_interfaces(cx, &mut uf, &mut bounds);
    let mut groups = Groups {
        known: Known {
            defs: cx.info.len(),
            impls: cx.impls.len(),
            joined: (0..cx.impls.len() as u32)
                .filter(|&i| !cx.impls[i as usize].methods.is_empty())
                .collect(),
        },
        ..Groups::default()
    };
    let roots = link_vtables(cx, &mut uf, &mut bounds, &mut groups.overrides);
    let mut by_root: FxHashMap<usize, usize> = FxHashMap::default();
    for i in 0..uf.nodes.len() {
        let r = uf.find(i);
        let g = *by_root.entry(r).or_insert_with(|| {
            groups.list.push(Group::default());
            groups.list.len() - 1
        });
        match uf.nodes[i] {
            Node::Def(d) if cx.try_fn(d).is_some_and(|f| f.is_generator) => {}
            Node::Def(d) => {
                groups.of.insert(d, g);
                groups.list[g].members.push(d);
            }
            Node::Slot(iface, s) => {
                groups.slots.insert((iface, s), g);
                let Some(i) = cx.iface(iface) else { continue };
                let Some(m) = i.methods.get(s as usize) else {
                    continue;
                };
                let owner = GroupOwner {
                    name: format!("{}.{}", i.name, m.name),
                    interface: true,
                    ret: m.ret,
                };
                if cx.ty.promise_payload(owner.ret).is_some() {
                    groups.list[g].promise = true;
                }
                groups.list[g].owner = Some(owner);
            }
        }
    }
    for root in roots {
        let Some(&g) = groups.of.get(&root) else {
            continue;
        };
        let g = &mut groups.list[g];
        if g.owner.as_ref().is_some_and(|o| o.interface) {
            continue;
        }
        let f = cx.fn_info(root);
        let owner = GroupOwner {
            name: f.name.rsplit("::").next().unwrap_or(&f.name).to_string(),
            interface: false,
            ret: f.ret,
        };
        // Getters cannot be `async`: a getter's errors are thrown, whatever it returns.
        if !f.is_getter && cx.ty.promise_payload(owner.ret).is_some() {
            g.promise = true;
        }
        g.owner = Some(owner);
    }
    for (n, b) in bounds {
        let i = uf.id(n);
        let g = by_root[&uf.find(i)];
        set_bound(cx, &mut groups.list[g], b);
    }
    groups
}

fn set_bound(cx: &mut Ctx, g: &mut Group, b: GroupBound) {
    let generic = b.decl.ty.is_some_and(|t| cx.mentions_params(t));
    if generic {
        if b.iface.is_some() {
            // Bounds in terms of different interfaces' parameters (`J<T> extends I<T>`) are not
            // comparable: the first one stands for the group.
            if g.bound.is_none() {
                g.bound = Some(b);
            }
            return;
        }
        report(
            cx,
            Diagnostic::error(
                "the `throws` clause of an overridden method cannot mention type parameters",
                b.decl.span,
            )
            .with_note("overrides are called through one vtable entry, which needs one error type"),
        );
        return;
    }
    match &g.bound {
        None => g.bound = Some(b),
        Some(old) if old.decl.ty.is_some_and(|t| cx.mentions_params(t)) => {}
        Some(old) => {
            let (a, c) = (cx.canon_error(old.decl.ty), cx.canon_error(b.decl.ty));
            if a != c {
                report(
                    cx,
                    Diagnostic::error(
                        format!(
                            "`{}` and `{}` declare different `throws` for methods dispatched together",
                            old.owner, b.owner
                        ),
                        b.decl.span,
                    )
                    .with_label(old.decl.span, "the other declaration"),
                );
            }
        }
    }
}

/// Report `d` unless an earlier build of the groups did: they are built again with what checking
/// made (`throws::infer_all`), and a first build may already have seen the same bounds.
fn report(cx: &mut Ctx, d: Diagnostic) {
    let at = |d: &Diagnostic| d.labels.first().map(|l| l.span);
    let seen = cx
        .all_diags()
        .any(|e| e.message == d.message && at(e) == at(&d));
    if !seen {
        cx.error(d);
    }
}

/// The module of `velt/ops`'s interfaces, in a check by units whose program doesn't load it: a type
/// with a `/` implements its `Div` only where the module is loaded (`collect::operators`), and
/// std's unit holds every module. Then the operators of no two types share an error type: a
/// vector's `/`, and what calls it, throws nothing of what `BigInt`'s does. std's own stage, which
/// no program's modules may change, leaves them out too (none of std's other modules loads this
/// one): a program that has it raises what they throw (`std_callers`).
fn operators_left_out(cx: &Ctx) -> Option<usize> {
    use crate::units::Stage;
    let ops = crate::collect::exports::std_module(cx, velt_common::std_module!(ops_operators))?;
    let extra = cx.modules.get(ops).is_some_and(|m| m.extra);
    (cx.units_stage == Stage::Std || extra).then_some(ops)
}

/// The methods whose groups are left out ([`operators_left_out`]): what they throw is still a
/// program's to say, one's that loads the module.
pub(crate) fn operator_methods(cx: &Ctx) -> rustc_hash::FxHashSet<DefId> {
    let Some(ops) = operators_left_out(cx) else {
        return Default::default();
    };
    let of_ops = |i: DefId| cx.iface(i).is_some_and(|i| i.module == ops);
    let impls = cx.impls.iter().filter(|imp| of_ops(imp.iface));
    impls.flat_map(|imp| imp.methods.iter().copied()).collect()
}

/// Do the methods of `imp` join the groups of its interface's slots: is it of a module the program
/// has (`lazy_std::exists`), and not of `left_out` ([`operators_left_out`])?
fn joins(cx: &Ctx, imp: &ImplDef, left_out: Option<usize>) -> bool {
    if left_out.is_some() && cx.iface(imp.iface).map(|i| i.module) == left_out {
        return false;
    }
    (imp.methods.iter()).any(|&m| crate::body::lazy_std::exists(cx, m))
}

fn link_interfaces(cx: &mut Ctx, uf: &mut UnionFind, bounds: &mut Vec<(Node, GroupBound)>) {
    let left_out = operators_left_out(cx);
    let impls: Vec<(DefId, Vec<DefId>)> = (cx.impls.iter())
        .filter(|imp| imp.methods.is_empty() || joins(cx, imp, left_out))
        .map(|imp| (imp.iface, imp.methods.clone()))
        .collect();
    for (iface, methods) in impls {
        for (slot, m) in methods.into_iter().enumerate() {
            uf.union(Node::Slot(iface, slot as u32), Node::Def(m));
        }
    }
    // The interfaces of the modules the program has (`lazy_std::defs_of`: by units, std's unit holds
    // every module, and reading a definition decodes it).
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::IFACE) {
        let DefInfo::Iface(info) = &cx.info[i] else {
            continue;
        };
        let iface = DefId(i as u32);
        for (slot, m) in info.methods.iter().enumerate() {
            let node = Node::Slot(iface, slot as u32);
            uf.id(node);
            if let Some(d) = m.default {
                uf.union(node, Node::Def(d));
            }
            if let Some(decl) = m.throws {
                let owner = format!("{}.{}", info.name, m.name);
                let iface = Some(iface);
                bounds.push((node, GroupBound { decl, owner, iface }));
            }
        }
    }
    // A method of `want` is filled by the method of that name of `have` (`upcast_impl`).
    for (have, want) in cx.synth_ifaces.upcasts.clone() {
        let (Some(h), Some(w)) = (cx.iface(have), cx.iface(want)) else {
            continue;
        };
        for (j, m) in w.methods.iter().enumerate() {
            if let Some(s) = h.methods.iter().position(|x| x.name == m.name) {
                uf.union(Node::Slot(want, j as u32), Node::Slot(have, s as u32));
            }
        }
        // So are a field's getter and setter slots, whose accessors may throw (after the
        // methods: the getters, then the setters, `Ctx::setter_slot`).
        let (wn, hn) = (w.methods.len(), h.methods.len());
        let (wf, hf) = (w.fields.len(), h.fields.len());
        for (j, f) in w.fields.iter().enumerate() {
            let method = |n: &str| h.methods.iter().position(|m| m.name == n);
            let getter = |n: &str| h.methods.iter().position(|m| m.is_getter && m.name == n);
            // A getter (and setter) method fills a field's slots too (`upcast_impl`).
            let (get, set) = match h.fields.iter().position(|x| x.name == f.name) {
                Some(s) => (Some(hn + s), Some(hn + hf + s)),
                // (A method a `Partial` reads as a function is no member of its getter's group.)
                None => (getter(&f.name), method(&format!("set {}", f.name))),
            };
            for (wat, hat) in [(wn + j, get), (wn + wf + j, set)] {
                if let Some(hat) = hat {
                    uf.union(Node::Slot(want, wat as u32), Node::Slot(have, hat as u32));
                }
            }
        }
    }
}

/// Link every vtable slot's base method with its overrides; returns the base methods (the
/// slots each class introduces).
fn link_vtables(
    cx: &mut Ctx,
    uf: &mut UnionFind,
    bounds: &mut Vec<(Node, GroupBound)>,
    overrides: &mut Vec<(u32, DefId, DefId)>,
) -> Vec<DefId> {
    let mut roots = vec![];
    // The classes and structs of the modules the program has (`lazy_std::defs_of`).
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        let DefInfo::Adt(a) = &cx.info[i] else {
            continue;
        };
        // Slots a vtable the program extended only pads are none (`Ctx::vtable_entries`).
        let base_vtable = (a.base.and_then(|b| cx.class_of(b)))
            .map(|(bd, _)| cx.vtable_entries(bd))
            .unwrap_or_default();
        let vtable = cx.vtable_entries(DefId(i as u32));
        let own = vtable
            .iter()
            .enumerate()
            .filter_map(|(s, m)| Some((s, (*m)?)));
        for (slot, m) in own {
            uf.id(Node::Def(m));
            match base_vtable.get(slot).copied().flatten() {
                Some(b) => {
                    uf.union(Node::Def(b), Node::Def(m));
                    if b != m {
                        overrides.push((slot as u32, b, m));
                    }
                }
                None => {
                    let decl = cx.try_fn(m).and_then(|f| f.declared_throws);
                    if let Some(decl) = decl.or_else(|| written_rejection(cx, m)) {
                        let owner = cx.fn_info(m).name.clone();
                        let iface = None;
                        bounds.push((Node::Def(m), GroupBound { decl, owner, iface }));
                    }
                    if cx.try_fn(m).is_some() {
                        roots.push(m);
                    }
                }
            }
        }
    }
    roots
}

/// The error type written in the promise a synchronous base method returns (`read():
/// Promise<u8[], IoError>`, abstract or not), as a bound of its group: what an `async` override
/// may reject with, as an interface method's promise bounds its implementations
/// (`collect::sigs::promise_throws`). A `Promise<T>` written without one is a site
/// (`promise_sites`): its overrides give it their errors.
fn written_rejection(cx: &mut Ctx, m: DefId) -> Option<DeclaredThrows> {
    let f = cx.fn_info(m);
    if f.is_async || f.is_generator || f.is_getter {
        return None;
    }
    let (ret, span) = (f.ret, f.ret_span?);
    let e = cx.ty.promise_error(ret).filter(|e| *e != cx.ty.never)?;
    if cx.site_in(span, ret).is_some() {
        return None;
    }
    Some(DeclaredThrows {
        ty: cx.canon_error(Some(e)),
        span,
        from_body: false,
        written: None,
        by_c: false,
    })
}

/// Bound `b` as member `m` sees it: a bound mentioning the parameters of its interface, with
/// the interface arguments of `m`'s owner (`class R implements Iterator<i64, IoError>`: `E` is
/// `IoError`; a default body or an interface extending it: in that interface's terms). `None`
/// when `m` does not throw.
pub(crate) fn member_bound(cx: &mut Ctx, b: &GroupBound, m: DefId) -> Option<TyId> {
    let t = b.decl.ty?;
    let Some(iface) = b.iface.filter(|_| cx.mentions_params(t)) else {
        return cx.canon_error(Some(t));
    };
    let owner = cx.try_fn(m).and_then(|f| f.owner);
    let args = match owner {
        Some(o) if o == iface => return cx.canon_error(Some(t)),
        Some(o) => iface_args_of(cx, o, iface, 0),
        None => None,
    };
    let args = args.or_else(|| impl_args(cx, iface, m));
    let t = match args {
        Some(args) => cx.subst(t, &args),
        None => t,
    };
    cx.canon_error(Some(t))
}

/// The arguments of `iface` as type (class, struct or interface) `d` implements or extends it,
/// in `d`'s terms: through its `implements` list, the interfaces those extend, and its base
/// classes.
fn iface_args_of(cx: &mut Ctx, d: DefId, iface: DefId, depth: u32) -> Option<Vec<TyId>> {
    if depth > 64 {
        return None;
    }
    if let Some(i) = cx.iface(d) {
        return i
            .parents
            .iter()
            .find(|p| p.iface == iface)
            .map(|p| p.args.clone());
    }
    let a = cx.adt(d)?;
    let (implements, base) = (a.implements.clone(), a.base);
    for imp in implements {
        if imp.iface == iface {
            return Some(imp.args);
        }
        if let Some(args) = iface_args_of(cx, imp.iface, iface, depth + 1) {
            return Some(args.iter().map(|t| cx.subst(*t, &imp.args)).collect());
        }
    }
    let (bd, bargs) = base.and_then(|b| cx.class_of(b))?;
    let args = iface_args_of(cx, bd, iface, depth + 1)?;
    Some(args.iter().map(|t| cx.subst(*t, &bargs)).collect())
}

/// The interface arguments of an implementation of `iface` that uses `m` (`extend` blocks).
fn impl_args(cx: &mut Ctx, iface: DefId, m: DefId) -> Option<Vec<TyId>> {
    let imp = cx.impls.iter().find(|imp| imp.methods.contains(&m))?;
    let (own, own_args) = (imp.iface, imp.iface_args.clone());
    if own == iface {
        return Some(own_args);
    }
    // A slot `iface` declares, implemented through an interface extending it (an adapter of
    // `IterableIterator` implements `Iterator`'s `next`).
    let args = iface_args_of(cx, own, iface, 0)?;
    Some(args.iter().map(|a| cx.subst(*a, &own_args)).collect())
}
