//! Resolving throw sources from what is known now ([`super::throws_now`], [`super::srcs_now`])
//! with a stack of frames on the heap, for a walk that has used the stack budget: a call's
//! sources lead to the callee's, so a chain of 50,000 functions whose bodies are checked already
//! nests three calls per function in the recursive walk and would overflow the checking
//! thread's stack (#3974). The frames do what the recursive functions in `throws/mod.rs` do, in
//! the same order: each source in turn, each group member before the group's provisional
//! sources, with the same visited sets, so where the walk changes over makes no difference to
//! what it finds. (The recursive walk stays for the common case: it is cheaper per call.)

use std::cell::RefCell;

use crate::ctx::Ctx;
use crate::defs::{BodyState, ThrowSrc};
use crate::hir::{DefId, TyId};

use super::{foreign_bound_slot, groups, slot_clause, slot_name, subst_error, Visited};

/// A resolution waiting for what its current child throws.
enum Frame {
    /// The sources `srcs`, the first `i` of them counted into `acc`. With `hint`, they are the
    /// body's sources of a function whose body is being checked: its previous check's hint
    /// counts too (a call into a recursion).
    Srcs {
        srcs: Vec<ThrowSrc>,
        i: u32,
        acc: Option<TyId>,
        hint: Option<DefId>,
    },
    Group(Box<GroupFrame>),
    /// A call through slot `slot` of `iface`: group `g`'s error type, then the slot's hint.
    Slot {
        iface: DefId,
        slot: u32,
        g: u32,
        started: bool,
    },
}

/// The members of a dispatch group, then the provisional sources found for it; `next` counts
/// both, members first.
struct GroupFrame {
    members: Vec<DefId>,
    provisional: Vec<Vec<ThrowSrc>>,
    next: usize,
    acc: Option<TyId>,
}

/// What the frame on top needs next.
enum Step {
    /// What `d` throws in its own generic context.
    Def(DefId),
    /// What the body of group member `d` throws.
    Member(DefId),
    Slot(DefId, u32),
    Group(u32),
    Srcs(Vec<ThrowSrc>),
    /// The frame is done: what it throws.
    Return(Option<TyId>),
}

/// A child resolution started: known at once, or its frame pushed.
enum Started {
    Known(Option<TyId>),
    Pushed,
}

thread_local! {
    /// An empty frame stack whose capacity a walk reuses (a walk inside a walk, from a body
    /// checked on demand, starts its own).
    static SPARE: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

/// Does the walk continue on the heap here: has the checking thread used its stack budget?
#[inline(always)]
pub(super) fn on_heap(v: &Visited) -> bool {
    #[cfg(test)]
    if super::walk_tests::HEAP.get() {
        return true;
    }
    // The address of a local of the caller's frame (the stack grows down on every target).
    let marker = 0u8;
    (std::hint::black_box(&marker) as *const u8 as usize) < v.heap_below
}

/// What `srcs` throw, counting what `visited` holds as counted.
pub(super) fn srcs(cx: &mut Ctx, srcs: Vec<ThrowSrc>, visited: &mut Visited) -> Option<TyId> {
    let mut stack = SPARE.take();
    stack.push(srcs_frame(srcs, None));
    let t = run(cx, &mut stack, visited);
    SPARE.set(stack);
    t
}

/// Run the frames on `stack` until they are all done (it is empty then).
fn run(cx: &mut Ctx, stack: &mut Vec<Frame>, v: &mut Visited) -> Option<TyId> {
    // What the frame popped (or the child known at once) last returned, for the frame on top.
    let mut ret: Option<Option<TyId>> = None;
    loop {
        let top = stack.last_mut().expect("ICE: throws walk has a frame");
        let started = match resume(cx, top, ret.take(), v) {
            Step::Return(t) => {
                stack.pop();
                if stack.is_empty() {
                    return t;
                }
                ret = Some(t);
                continue;
            }
            Step::Def(d) => def_start(cx, d, v, stack),
            Step::Member(d) => own_start(cx, d, v, stack),
            Step::Slot(iface, slot) => slot_start(cx, iface, slot, stack),
            Step::Group(g) => group_start(cx, g as usize, v, stack),
            Step::Srcs(srcs) => {
                stack.push(srcs_frame(srcs, None));
                Started::Pushed
            }
        };
        if let Started::Known(t) = started {
            ret = Some(t);
        }
    }
}

fn srcs_frame(srcs: Vec<ThrowSrc>, hint: Option<DefId>) -> Frame {
    Frame::Srcs {
        srcs,
        i: 0,
        acc: None,
        hint,
    }
}

/// Continue frame `f`; `ret` is what its last child returned.
fn resume(cx: &mut Ctx, f: &mut Frame, ret: Option<Option<TyId>>, v: &mut Visited) -> Step {
    match f {
        Frame::Srcs { srcs, i, acc, hint } => {
            if let Some(t) = ret {
                let t = match &srcs[*i as usize] {
                    ThrowSrc::Call(_, targs, _) => subst_error(cx, t, targs),
                    ThrowSrc::Slot { args, .. } => subst_error(cx, t, args),
                    _ => {
                        // `Defaults`: its initializers' sources are counted.
                        v.inits.leave();
                        t
                    }
                };
                *acc = cx.join_errors(*acc, t);
                *i += 1;
            }
            while let Some(s) = srcs.get(*i as usize) {
                let t = match s {
                    ThrowSrc::Direct(t, _) => cx.trap_call_error(*t).unwrap_or(Some(*t)),
                    ThrowSrc::Through(..) => None,
                    ThrowSrc::AnyCall(_) => cx.any_type().filter(|_| cx.any_calls_now()),
                    ThrowSrc::Indirect(t, site, _) => cx.indirect_error(*t, *site),
                    ThrowSrc::Call(g, ..) => return Step::Def(*g),
                    ThrowSrc::Slot { iface, slot, .. } => return Step::Slot(*iface, *slot),
                    ThrowSrc::Defaults(d, args, span) => {
                        if !v.inits.enter(&cx.ty, *d, args) {
                            *i += 1;
                            continue;
                        }
                        #[cfg(test)]
                        super::walk_tests::count(super::walk_tests::Kind::Inits);
                        return Step::Srcs(super::defaults_srcs(cx, *d, args, *span));
                    }
                };
                *acc = cx.join_errors(*acc, t);
                *i += 1;
            }
            match hint {
                Some(d) => {
                    let h = cx.recursion_hint(*d);
                    Step::Return(cx.join_errors(*acc, h))
                }
                None => Step::Return(*acc),
            }
        }
        Frame::Group(gf) => {
            if let Some(t) = ret {
                let t = t.filter(|t| !cx.mentions_params(*t));
                gf.acc = cx.join_errors(gf.acc, t);
            }
            let k = gf.next;
            gf.next += 1;
            if let Some(&m) = gf.members.get(k) {
                return Step::Member(m);
            }
            match gf.provisional.get_mut(k - gf.members.len()) {
                Some(p) => {
                    #[cfg(test)]
                    super::walk_tests::count(super::walk_tests::Kind::Provisional);
                    Step::Srcs(std::mem::take(p))
                }
                None => Step::Return(gf.acc),
            }
        }
        Frame::Slot {
            iface,
            slot,
            g,
            started,
        } => {
            if !*started {
                *started = true;
                return Step::Group(*g);
            }
            let now = ret.expect("ICE: slot frame resumed without the group's error type");
            Step::Return(match cx.slot_hint(*iface, *slot) {
                Some(h) => cx.join_errors(now, Some(h)),
                None => now,
            })
        }
    }
}

/// `d`'s error type in its own generic context: written, its dispatch group's, or its body's.
fn def_start(cx: &mut Ctx, d: DefId, v: &mut Visited, stack: &mut Vec<Frame>) -> Started {
    let Some(f) = cx.try_fn(d) else {
        return Started::Known(None);
    };
    if let Some(decl) = f.declared_throws {
        return Started::Known(decl.ty);
    }
    if cx.throw_groups().group_of(d).is_some() {
        // Object literals may add members to its group (`body::literal_hosts`).
        let f = cx.fn_info(d);
        let name = f
            .name
            .rsplit(['.', ':'])
            .next()
            .unwrap_or(&f.name)
            .to_string();
        crate::body::literal_hosts::ensure_named(cx, &name);
    }
    let Some(g) = cx.throw_groups().group_of(d) else {
        return own_start(cx, d, v, stack);
    };
    match cx.throw_groups().list[g].bound.clone() {
        Some(b) => Started::Known(groups::member_bound(cx, &b, d)),
        None => group_start(cx, g, v, stack),
    }
}

/// What `d`'s body throws (its body is checked on demand).
fn own_start(cx: &mut Ctx, d: DefId, v: &mut Visited, stack: &mut Vec<Frame>) -> Started {
    if !v.fns.insert(d) {
        return Started::Known(None);
    }
    let Some(f) = cx.try_fn(d) else {
        return Started::Known(None);
    };
    if let Some(decl) = f.declared_throws {
        return Started::Known(decl.ty);
    }
    // A call back into a function whose body is being checked (recursion): its sources are not
    // known yet; count what it threw in the previous check, when the program is checked again
    // for it (`Ctx::recursion_found_late`).
    let in_progress = f.state == BodyState::InProgress;
    crate::body::recheck::asks_throws(cx, d);
    if in_progress {
        crate::body::recheck::read_throws(cx, d);
    }
    crate::body::ensure_body(cx, d);
    let Some(f) = cx.try_fn(d) else {
        return Started::Known(None);
    };
    let srcs = f.throw_srcs.clone();
    #[cfg(test)]
    super::walk_tests::count(match in_progress {
        true => super::walk_tests::Kind::Recursion,
        false => super::walk_tests::Kind::Body,
    });
    stack.push(srcs_frame(srcs, in_progress.then_some(d)));
    Started::Pushed
}

fn group_start(cx: &mut Ctx, g: usize, v: &mut Visited, stack: &mut Vec<Frame>) -> Started {
    let group = cx.throw_groups().list[g].clone();
    if let Some(b) = group.bound {
        return Started::Known(b.decl.ty);
    }
    // The methods of object literals being checked, not yet implementations (read before any
    // body is checked here: one may add an implementation, which renumbers the groups).
    let mut provisional: Vec<Vec<ThrowSrc>> = vec![];
    for (k, (i, s, srcs)) in cx.provisional_slots.clone().into_iter().enumerate() {
        if cx.throw_groups().slot_group(i, s) == Some(g) && v.provisional.insert(k) {
            provisional.push(srcs);
        }
    }
    #[cfg(test)]
    super::walk_tests::count(super::walk_tests::Kind::Group);
    stack.push(Frame::Group(Box::new(GroupFrame {
        members: group.members,
        provisional,
        next: 0,
        acc: None,
    })));
    Started::Pushed
}

/// What a call through slot `slot` of `iface` throws, in the interface's terms.
fn slot_start(cx: &mut Ctx, iface: DefId, slot: u32, stack: &mut Vec<Frame>) -> Started {
    if let Some(t) = slot_clause(cx, iface, slot) {
        return Started::Known(t);
    }
    if let Some(t) = foreign_bound_slot(cx, iface, slot) {
        return Started::Known(t.ok().flatten());
    }
    // Object literals may add implementations of the slot (`body::literal_hosts`).
    if let Some(name) = slot_name(cx, iface, slot) {
        crate::body::literal_hosts::ensure_named(cx, &name);
    }
    match cx.throw_groups().slot_group(iface, slot) {
        Some(g) => {
            #[cfg(test)]
            super::walk_tests::count(super::walk_tests::Kind::Slot);
            stack.push(Frame::Slot {
                iface,
                slot,
                g: g as u32,
                started: false,
            });
            Started::Pushed
        }
        // Implementations found after a body read the slot, in the previous check.
        None => Started::Known(match cx.slot_hint(iface, slot) {
            Some(h) => cx.join_errors(None, Some(h)),
            None => None,
        }),
    }
}
