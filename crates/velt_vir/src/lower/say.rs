//! How types, definitions and what lowering makes are said in a question or an answer
//! ([`Say`], record.rs).

use std::rc::Rc;

use velt_sema::hir::{DefId, TyId};

use super::record::{Said, Say};
use super::FuncId;
use crate::vir::{AggId, Ty};

impl Say for crate::vir::Inline {
    fn say(&self) -> Said {
        Said::Num(*self as u64)
    }
}

impl Say for AggId {
    fn say(&self) -> Said {
        Said::Agg(*self)
    }
}

impl Say for Ty {
    fn say(&self) -> Said {
        match self {
            Ty::Agg(a) => a.say(),
            t => format!("{t:?}").say(),
        }
    }
}

impl Say for velt_sema::hir::ThisUse {
    fn say(&self) -> Said {
        Said::Num(*self as u64)
    }
}

impl Say for velt_sema::hir::PassMode {
    fn say(&self) -> Said {
        format!("{self:?}").say()
    }
}

impl Say for super::impl_lookup::Fit {
    fn say(&self) -> Said {
        Said::List(vec![
            Said::Imp(self.index),
            self.ty.say(),
            self.binds.as_slice().say(),
        ])
    }
}

impl Say for velt_sema::hir::FnShape {
    fn say(&self) -> Said {
        (self.name.clone(), self.length, self.wraps).say()
    }
}

impl Say for super::async_fn::AsyncInfo {
    fn say(&self) -> Said {
        (self.state, self.inputs.as_slice(), self.result, self.ctx).say()
    }
}

impl<T: Say + ?Sized> Say for Rc<T> {
    fn say(&self) -> Said {
        (**self).say()
    }
}

impl Say for () {
    fn say(&self) -> Said {
        Said::List(vec![])
    }
}

impl Say for bool {
    fn say(&self) -> Said {
        Said::Num(u64::from(*self))
    }
}

impl Say for u32 {
    fn say(&self) -> Said {
        Said::Num(u64::from(*self))
    }
}

impl Say for i128 {
    fn say(&self) -> Said {
        self.to_string().say()
    }
}

impl Say for velt_sema::hir::DynMember {
    fn say(&self) -> Said {
        let what = format!("{:?} {} {}", self.kind, self.name, self.rest);
        (what, self.def, self.owner).say()
    }
}

impl Say for u64 {
    fn say(&self) -> Said {
        Said::Num(*self)
    }
}

impl Say for super::class_ids::ClassKey {
    fn say(&self) -> Said {
        (self.id, self.depth).say()
    }
}

impl Say for super::class_order::Record {
    fn say(&self) -> Said {
        format!("{self:?}").say()
    }
}

impl Say for usize {
    fn say(&self) -> Said {
        Said::Num(*self as u64)
    }
}

impl Say for TyId {
    fn say(&self) -> Said {
        Said::Ty(*self)
    }
}

impl Say for DefId {
    fn say(&self) -> Said {
        Said::Def(*self)
    }
}

impl Say for str {
    fn say(&self) -> Said {
        Said::Text(self.into())
    }
}

impl Say for String {
    fn say(&self) -> Said {
        self.as_str().say()
    }
}

impl Say for velt_common::Span {
    fn say(&self) -> Said {
        Said::At(*self)
    }
}

impl<T: Say> Say for Option<T> {
    fn say(&self) -> Said {
        Said::List(self.iter().map(Say::say).collect())
    }
}

impl<T: Say> Say for [T] {
    fn say(&self) -> Said {
        Said::List(self.iter().map(Say::say).collect())
    }
}

impl<T: Say> Say for Vec<T> {
    fn say(&self) -> Said {
        self.as_slice().say()
    }
}

impl<T: Say + ?Sized> Say for &T {
    fn say(&self) -> Said {
        (**self).say()
    }
}

impl<A: Say, B: Say, C: Say, D: Say> Say for (A, B, C, D) {
    fn say(&self) -> Said {
        Said::List(vec![self.0.say(), self.1.say(), self.2.say(), self.3.say()])
    }
}

impl Say for velt_sema::hir::DecoratorTarget {
    fn say(&self) -> Said {
        Said::Unsaid
    }
}

impl Say for super::VtableKey {
    fn say(&self) -> Said {
        let (kind, of) = match self {
            Self::Class(t) => ("class", t.say()),
            Self::Disposed(t) => ("disposed", t.say()),
            Self::Impl(i, t) => ("impl", Said::List(vec![Said::Imp(*i), t.say()])),
            Self::Closure(i, t) => ("closure", Said::List(vec![Said::Imp(*i), t.say()])),
            Self::ClosureAny(i, t) => ("closure any", Said::List(vec![Said::Imp(*i), t.say()])),
            Self::Nothing(t) => ("nothing", t.say()),
        };
        Said::List(vec![kind.say(), of])
    }
}

impl Say for super::boxing::CycleKey {
    fn say(&self) -> Said {
        match self {
            Self::Fixed(ps, r, throws, rest) => (ps.as_slice(), *r, *throws, *rest).say(),
            Self::Generic(d) => d.say(),
        }
    }
}

impl Say for super::fresh_fns::FnKey {
    fn say(&self) -> Said {
        match self {
            Self::Fixed(ps, r, rest) => (ps.as_slice(), *r, *rest).say(),
            Self::Generic(d, ts) => (*d, ts.as_slice()).say(),
        }
    }
}

impl Say for FuncId {
    fn say(&self) -> Said {
        Said::Func(*self)
    }
}

impl<A: Say, B: Say> Say for (A, B) {
    fn say(&self) -> Said {
        Said::List(vec![self.0.say(), self.1.say()])
    }
}

impl<A: Say, B: Say, C: Say> Say for (A, B, C) {
    fn say(&self) -> Said {
        Said::List(vec![self.0.say(), self.1.say(), self.2.say()])
    }
}
