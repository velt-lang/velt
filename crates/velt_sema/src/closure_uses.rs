//! Is a closure said to be only called used any other way? What throws and how a closure gives its
//! result go by lowering's own list of those (velt_vir `known_calls.rs`), which knows a closure by the
//! names in scope as it walks. This looks at each program again another way, by where the closures are
//! made and by what is captured, and asks that list nothing: a compiler with its checks on runs it, as
//! a call of the wrong form is seen nowhere else.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Program, Stmt, StmtKind as S,
};
use crate::visit_ref::{self, Visit};

/// The variable of a function.
type Var = (DefId, LocalId);

/// The first of the closures `called` of `p` that is anything but the one value of a constant whose
/// every use is a call of it, with the place. A call that `knows` takes for one of any function counts
/// too: it goes by the type, whose form the closure's code hasn't.
pub fn used_otherwise(
    p: &Program,
    called: &FxHashSet<DefId>,
    knows: &dyn Fn(&Expr) -> Option<DefId>,
) -> Option<(DefId, Span)> {
    if called.is_empty() {
        return None;
    }
    let mut made = Made {
        called,
        of: DefId(0),
        held: FxHashMap::default(),
        makers: vec![],
        inits: FxHashSet::default(),
        other: None,
    };
    for (d, body) in bodies(p) {
        made.of = d;
        visit_ref::block(body, &mut made);
    }
    let Made {
        mut held,
        makers,
        other: None,
        ..
    } = made
    else {
        return made.other;
    };
    // A closure's variable for what it captures is the variable captured, through each closure around it.
    loop {
        let known = held.len();
        for &(of, c) in &makers {
            let Def::Fn(f) = p.def(c) else { continue };
            for cap in &f.captures {
                if let Some(&d) = held.get(&(of, cap.outer)) {
                    held.insert((c, cap.inner), d);
                }
            }
        }
        if held.len() == known {
            break;
        }
    }
    let mut uses = Uses {
        held: &held,
        knows,
        of: DefId(0),
        callees: FxHashSet::default(),
        other: None,
    };
    for (d, body) in bodies(p) {
        uses.of = d;
        visit_ref::block(body, &mut uses);
    }
    uses.other
}

fn bodies(p: &Program) -> impl Iterator<Item = (DefId, &crate::hir::Block)> {
    (p.defs.iter().enumerate()).filter_map(|(i, d)| match d {
        Def::Fn(f) => Some((DefId(i as u32), &f.body.block)),
        _ => None,
    })
}

/// The closure that `e` makes: by its literal, or as another member of the group of the one that runs.
fn closure(e: &Expr) -> Option<DefId> {
    match &e.kind {
        E::Closure(d) => Some(*d),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::ClosureSibling(d)),
            ..
        } => Some(*d),
        _ => None,
    }
}

fn place(e: &Expr) -> usize {
    std::ptr::from_ref(e) as usize
}

/// Where the closures are made.
struct Made<'a> {
    called: &'a FxHashSet<DefId>,
    of: DefId,
    held: FxHashMap<Var, DefId>,
    /// Each closure's literal, with the function it is in.
    makers: Vec<(DefId, DefId)>,
    /// The expressions that give a variable its value.
    inits: FxHashSet<usize>,
    other: Option<(DefId, Span)>,
}

impl Made<'_> {
    fn given(&mut self, l: LocalId, value: &Expr) {
        if let Some(d) = closure(value).filter(|d| self.called.contains(d)) {
            self.inits.insert(place(value));
            if let Some(was) = self.held.insert((self.of, l), d).filter(|&was| was != d) {
                self.other.get_or_insert((was, value.span));
            }
        }
    }
}

impl Visit for Made<'_> {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let {
            local,
            init: Some(e),
        } = &s.kind
        {
            self.given(*local, e);
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let E::Assign { place, value } = &e.kind {
            if let E::Local(l, _) = place.kind {
                self.given(l, value);
            }
        }
        if let E::Closure(c) = e.kind {
            self.makers.push((self.of, c));
        }
        if let Some(d) = closure(e).filter(|d| self.called.contains(d)) {
            if !self.inits.contains(&place(e)) {
                self.other.get_or_insert((d, e.span));
            }
        }
    }
}

/// How the variables that hold them are used.
struct Uses<'a> {
    held: &'a FxHashMap<Var, DefId>,
    knows: &'a dyn Fn(&Expr) -> Option<DefId>,
    of: DefId,
    /// The variables called, and those given their value.
    callees: FxHashSet<usize>,
    other: Option<(DefId, Span)>,
}

impl Visit for Uses<'_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call {
                callee: Callee::Indirect(f),
                ..
            } => {
                let held = match f.kind {
                    E::Local(l, _) => self.held.get(&(self.of, l)).copied(),
                    _ => None,
                };
                if held.is_none_or(|d| (self.knows)(f) == Some(d)) {
                    self.callees.insert(place(f));
                }
            }
            E::Assign { place: to, value } if closure(value).is_some() => {
                self.callees.insert(place(to));
            }
            E::Local(l, _) => {
                if let Some(&d) = self.held.get(&(self.of, *l)) {
                    if !self.callees.contains(&place(e)) {
                        self.other.get_or_insert((d, e.span));
                    }
                }
            }
            _ => {}
        }
    }
}
