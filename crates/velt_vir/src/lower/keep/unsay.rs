//! What a question is about, or an answer is, read back from how it was noted (record.rs `Say`).

use velt_sema::hir::{DefId, TyId};

use crate::lower::record::Said;
use crate::vir::Ty;

/// What a question is about, read back.
pub(in crate::lower) trait Unsay: Sized {
    fn unsay(s: &Said) -> Option<Self>;
}

impl Unsay for TyId {
    fn unsay(s: &Said) -> Option<Self> {
        match s {
            Said::Ty(t) => Some(*t),
            _ => None,
        }
    }
}

impl Unsay for DefId {
    fn unsay(s: &Said) -> Option<Self> {
        match s {
            Said::Def(d) => Some(*d),
            _ => None,
        }
    }
}

impl Unsay for u64 {
    fn unsay(s: &Said) -> Option<Self> {
        match s {
            Said::Num(n) => Some(*n),
            _ => None,
        }
    }
}

impl Unsay for u32 {
    fn unsay(s: &Said) -> Option<Self> {
        u64::unsay(s)?.try_into().ok()
    }
}

impl Unsay for Said {
    fn unsay(s: &Said) -> Option<Self> {
        Some(s.clone())
    }
}

impl Unsay for crate::vir::AggId {
    fn unsay(s: &Said) -> Option<Self> {
        match s {
            Said::Agg(a) => Some(*a),
            _ => None,
        }
    }
}

impl Unsay for Ty {
    fn unsay(s: &Said) -> Option<Self> {
        match s {
            Said::Agg(a) => Some(Self::Agg(*a)),
            Said::Text(t) if **t == *"Unit" => Some(Self::Unit),
            Said::Text(t) => scalar_named(t),
            _ => None,
        }
    }
}

impl Unsay for i128 {
    fn unsay(s: &Said) -> Option<Self> {
        String::unsay(s)?.parse().ok()
    }
}

impl Unsay for crate::lower::FuncId {
    fn unsay(s: &Said) -> Option<Self> {
        match s {
            Said::Func(f) => Some(*f),
            _ => None,
        }
    }
}

impl Unsay for usize {
    fn unsay(s: &Said) -> Option<Self> {
        u64::unsay(s)?.try_into().ok()
    }
}

impl Unsay for bool {
    fn unsay(s: &Said) -> Option<Self> {
        Some(u64::unsay(s)? != 0)
    }
}

impl Unsay for velt_sema::hir::ReadFirst {
    fn unsay(s: &Said) -> Option<Self> {
        Self::ALL.into_iter().nth(u64::unsay(s)? as usize)
    }
}

impl Unsay for String {
    fn unsay(s: &Said) -> Option<Self> {
        match s {
            Said::Text(t) => Some(t.to_string()),
            _ => None,
        }
    }
}

impl Unsay for velt_common::Span {
    fn unsay(s: &Said) -> Option<Self> {
        match s {
            Said::At(at) => Some(*at),
            _ => None,
        }
    }
}

impl<T: Unsay> Unsay for Vec<T> {
    fn unsay(s: &Said) -> Option<Self> {
        match s {
            Said::List(l) => l.iter().map(T::unsay).collect(),
            _ => None,
        }
    }
}

impl<T: Unsay> Unsay for Option<T> {
    fn unsay(s: &Said) -> Option<Self> {
        match s {
            Said::List(l) => match l.as_slice() {
                [] => Some(None),
                [x] => Some(Some(T::unsay(x)?)),
                _ => None,
            },
            _ => None,
        }
    }
}

impl Unsay for () {
    fn unsay(s: &Said) -> Option<Self> {
        matches!(s, Said::List(l) if l.is_empty()).then_some(())
    }
}

/// Whole lists of these are read, never one: nothing asks about it.
macro_rules! never_asked {
    ($($t:ty)*) => {$(
        impl Unsay for $t {
            fn unsay(_: &Said) -> Option<Self> {
                None
            }
        }
    )*};
}
never_asked! {
    velt_sema::hir::CExport
    velt_sema::hir::DecoratorTarget
    velt_sema::hir::ThisUse
}

impl Unsay for crate::lower::boxing::CycleKey {
    fn unsay(s: &Said) -> Option<Self> {
        if let Said::Def(d) = s {
            return Some(Self::Generic(*d));
        }
        let (params, ret, throws, rest) = Unsay::unsay(s)?;
        Some(Self::Fixed(params, ret, throws, rest))
    }
}

impl Unsay for crate::lower::fresh_fns::FnKey {
    fn unsay(s: &Said) -> Option<Self> {
        if let Some((params, ret, rest)) = Unsay::unsay(s) {
            return Some(Self::Fixed(params, ret, rest));
        }
        let (d, ts) = Unsay::unsay(s)?;
        Some(Self::Generic(d, ts))
    }
}

macro_rules! tuples {
    ($($n:literal: $($t:ident $x:ident)*;)*) => {$(
        impl<$($t: Unsay),*> Unsay for ($($t,)*) {
            fn unsay(s: &Said) -> Option<Self> {
                match s {
                    Said::List(l) => match l.as_slice() {
                        [$($x),*] => Some(($($t::unsay($x)?,)*)),
                        _ => None,
                    },
                    _ => None,
                }
            }
        }
    )*};
}
tuples! {
    2: A a B b;
    3: A a B b C c;
    4: A a B b C c D d;
}

/// The scalar whose `Debug` form is `name`.
fn scalar_named(name: &str) -> Option<Ty> {
    let all = [
        Ty::I8,
        Ty::I16,
        Ty::I32,
        Ty::I64,
        Ty::U8,
        Ty::U16,
        Ty::U32,
        Ty::U64,
        Ty::F32,
        Ty::F64,
        Ty::Bool,
        Ty::Ptr,
        Ty::V128,
    ];
    all.into_iter().find(|s| format!("{s:?}") == name)
}
