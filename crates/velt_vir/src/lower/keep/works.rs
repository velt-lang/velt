//! A function by what it is built for, [`Work`]: read back in another context or program, it is
//! that one's function, built when it isn't there yet.

use velt_common::{FileId, Span};
use velt_sema::hir::{DefId, TyId};

use super::unsay::Unsay;
use crate::lower::frozen::KnownFn;
use crate::lower::module_state::Access;
use crate::lower::record::{Said, Say};
use crate::lower::{Glue, ThunkKind, Work};
use crate::vir::SrcLoc;

/// Each variant with its fields: one left out doesn't compile.
macro_rules! works {
    ($($name:ident { $($at:tt $x:ident: $t:ty),* })*) => {
        impl Say for Work {
            fn say(&self) -> Said {
                Said::List(match self {
                    $(Work::$name { $($at: $x),* } => vec![stringify!($name).say() $(, $x.say())*],)*
                })
            }
        }

        impl Unsay for Work {
            fn unsay(s: &Said) -> Option<Work> {
                let Said::List(l) = s else { return None };
                let [Said::Text(name), rest @ ..] = l.as_slice() else {
                    return None;
                };
                $(if &**name == stringify!($name) {
                    let [$($x),*] = rest else { return None };
                    return Some(Work::$name { $($at: <$t>::unsay($x)?),* });
                })*
                None
            }
        }
    };
}

works! {
    Fn { 0 a: DefId, 1 b: Vec<TyId> }
    Apart { 0 a: DefId, 1 b: Vec<TyId> }
    Glue { 0 a: Glue, 1 b: TyId }
    Thunk { 0 a: ThunkKind, 1 b: DefId, 2 c: Vec<TyId> }
    EnvDrop { 0 a: DefId, 1 b: Vec<TyId> }
    EnvDropFrame { 0 a: DefId, 1 b: Vec<TyId> }
    EnvClone { 0 a: DefId, 1 b: Vec<TyId> }
    EnvTrace { 0 a: DefId, 1 b: Vec<TyId> }
    EnvTransfer { 0 a: DefId, 1 b: Vec<TyId> }
    FnRoot {}
    FnSame {}
    Oob { 0 a: bool }
    UndefinedIndex { 0 a: bool, 1 b: bool }
    Tracked { 0 a: DefId, 1 b: Vec<TyId>, 2 c: SrcLoc }
    Checked { 0 a: Box<Work> }
    Read { 0 a: Box<Work> }
    ReadOwn { 0 a: Box<Work> }
    ByMode { 0 a: Box<Work> }
    Deferred { 0 a: Box<Work> }
    Frozen { 0 a: DefId, 1 b: Vec<TyId>, 2 c: u64, 3 d: Option<SrcLoc>, 4 e: Vec<KnownFn> }
    ArrayGrow {}
    ArrayTooLong {}
    RcOverflow {}
    ArrayAppend { 0 a: TyId }
    ArrayOwnerDrop {}
    KeyOrderMove {}
    Main {}
    SyncMainRoot {}
    MainFinish {}
    MainFailed {}
    Poll { 0 a: DefId, 1 b: Vec<TyId> }
    AsyncDrop { 0 a: DefId, 1 b: Vec<TyId> }
    AsyncHand { 0 a: DefId, 1 b: Vec<TyId> }
    AsyncCloseStart { 0 a: DefId, 1 b: Vec<TyId> }
    GenThrow { 0 a: DefId, 1 b: Vec<TyId> }
    GenReturn { 0 a: DefId, 1 b: Vec<TyId> }
    GenError { 0 a: DefId, 1 b: Vec<TyId> }
    ValuePoll { 0 a: DefId, 1 b: Vec<TyId> }
    ValueDrop { 0 a: DefId, 1 b: Vec<TyId> }
    AllPoll { 0 a: TyId }
    AllDrop { 0 a: TyId }
    RaceBoxPoll { 0 a: TyId }
    RaceBoxDrop { 0 a: TyId }
    SettledPoll {}
    WidenPoll { 0 a: TyId, 1 b: TyId }
    WidenDrop { 0 a: TyId, 1 b: TyId }
    AdoptPoll { 0 a: TyId }
    AdoptDrop { 0 a: TyId }
    Unclaimed { 0 a: TyId }
    Init { 0 a: TyId, 1 b: Option<TyId> }
    GenNew { 0 a: DefId, 1 b: Vec<TyId> }
    GenFree { 0 a: DefId, 1 b: Vec<TyId> }
    GenTrace { 0 a: DefId, 1 b: Vec<TyId> }
    ModuleInit { 0 a: u32, 1 b: u32 }
    ModuleSlot { 0 a: u32 }
    Constant { 0 a: DefId }
    ModuleDrop {}
    StaticsDrop {}
    ModuleAccess { 0 a: Access }
    ModuleCopy {}
    CExport { 0 a: u32 }
    AddressThunk { 0 a: DefId, 1 b: Vec<TyId> }
    CThunk { 0 a: DefId, 1 b: TyId }
    CTrampoline { 0 a: TyId, 1 b: u32 }
    CDrain { 0 a: TyId, 1 b: u32 }
}

/// Enums by name, each variant without a field, or with a number.
macro_rules! named {
    ($($of:ident { $($name:ident)* $(; $($numbered:ident)*)? })*) => {$(
        impl Say for $of {
            fn say(&self) -> Said {
                match self {
                    $($of::$name => stringify!($name).say(),)*
                    $($($of::$numbered(n) => (stringify!($numbered), *n).say(),)*)?
                }
            }
        }

        impl Unsay for $of {
            fn unsay(s: &Said) -> Option<$of> {
                let Said::Text(name) = s else {
                    let (_name, _n) = <(String, u32)>::unsay(s)?;
                    $($(if _name == stringify!($numbered) {
                        return Some($of::$numbered(_n));
                    })*)?
                    return None;
                };
                match &**name {
                    $(stringify!($name) => Some($of::$name),)*
                    _ => None,
                }
            }
        }
    )*};
}

named! {
    Access { State Process Block Ready Touch With WithEnd }
    Glue {
        Drop Clone Share SharePoll Format Eq Same SameValue KeySame Hash BitsEq BitsHash
        DataBitsEq DataBitsHash ObjDrop ObjDropDisposed CycleDispose CycleFields CycleFree
        CycleGone QueuedDrop AnyArrayLoop ExtrasDrop KeptCopy ObjClone ObjFormat
        ObjToString DynDrop DynClone DynFormat DynShare Transfer TransferRoot ObjTransfer
        DynTransfer ManyCheck ManyCheckStrict ManyCheckScoped ManyBoxScoped Trace TraceIn
        ObjTrace WeakRetain WeakRelease WeakBoxTrace AnyTruthy AnySame AnyNumber AnyHash
        AnyGet AnyGetNamed AnyIndex AnyCall AnyApply AnyApplyThis AnySet AnySetIndex
        AnyTrySet AnyHas AnyDelete AnyMember AnyAwait AnyKeys AnyReflect AnyAccessor
        ProxyGet ProxyGetTry SpreadCopy ProxySet AnyIface AnyIfaceMember FnTakesValue
        FnLength FnName FnKind AnyNumeric AnyNumericOrError AnyNumberError Uncaught
        AnyNumericExact AnyNumericFits AnyNeverCall AnyUnbox AnyUnboxTry AnyUnboxKept
        AnyUnboxTryKept AnyUnboxTryWritten AnyElements AnyItemsFit AnyMembersFit
        AnyNumbersKept AnyErrorInto CallPlain JsText ViewDrop MirrorDrop CellRelease ToAny ToAnyParam FromAny
        FromAnyView FromAnyKept FromAnyViewKept SpreadTaken UntoldClone UntoldTransfer AnyCallHeld
        AnyGetRest AnySetRest AnyCallRest AnyDropArgs SpreadFields SpreadKeep SpreadTake WatchLocked
        EnvReplaced
        ; ArrowDefault ArrowCode
    }
}

impl Say for ThunkKind {
    fn say(&self) -> Said {
        match self {
            ThunkKind::Env(t) => t.say(),
            ThunkKind::SelfData => 0u32.say(),
            ThunkKind::BoxedClosure => 1u32.say(),
            ThunkKind::Unbound => 2u32.say(),
            ThunkKind::Closure(t) => (3u32, *t).say(),
            ThunkKind::SelfThrows(t) => (4u32, *t).say(),
        }
    }
}

impl Unsay for ThunkKind {
    fn unsay(s: &Said) -> Option<ThunkKind> {
        match s {
            Said::Num(0) => Some(ThunkKind::SelfData),
            Said::Num(1) => Some(ThunkKind::BoxedClosure),
            Said::Num(2) => Some(ThunkKind::Unbound),
            _ => match <(u32, TyId)>::unsay(s) {
                Some((3, t)) => Some(ThunkKind::Closure(t)),
                Some((4, t)) => Some(ThunkKind::SelfThrows(t)),
                _ => Option::<TyId>::unsay(s).map(ThunkKind::Env),
            },
        }
    }
}

impl Say for Box<Work> {
    fn say(&self) -> Said {
        (**self).say()
    }
}

impl Unsay for Box<Work> {
    fn unsay(s: &Said) -> Option<Box<Work>> {
        Work::unsay(s).map(Box::new)
    }
}

impl Say for SrcLoc {
    fn say(&self) -> Said {
        // Its file by name, whose number is this program's; the location of no file has none.
        let file = (self.file != u32::MAX).then(|| Span::new(FileId(self.file), 0, 0));
        (file, self.line, self.col).say()
    }
}

impl Unsay for SrcLoc {
    fn unsay(s: &Said) -> Option<SrcLoc> {
        let (file, line, col) = <(Option<Span>, u32, u32)>::unsay(s)?;
        let file = file.map_or(u32::MAX, |f| f.file.0);
        Some(SrcLoc { file, line, col })
    }
}

impl Say for KnownFn {
    fn say(&self) -> Said {
        (self.param, self.def, self.targs.as_slice(), self.captures).say()
    }
}

impl Unsay for KnownFn {
    fn unsay(s: &Said) -> Option<KnownFn> {
        let (param, def, targs, captures) = Unsay::unsay(s)?;
        Some(KnownFn {
            param,
            def,
            targs,
            captures,
        })
    }
}

impl Unsay for crate::lower::VtableKey {
    fn unsay(s: &Said) -> Option<Self> {
        let Said::List(l) = s else { return None };
        let [Said::Text(kind), of] = l.as_slice() else {
            return None;
        };
        let of_impl = || match of {
            Said::List(l) => match l.as_slice() {
                [Said::Imp(i), t] => Some((*i, t)),
                _ => None,
            },
            _ => None,
        };
        Some(match &**kind {
            "class" => Self::Class(TyId::unsay(of)?),
            "disposed" => Self::Disposed(TyId::unsay(of)?),
            "impl" => Self::Impl(of_impl()?.0, Unsay::unsay(of_impl()?.1)?),
            "closure" => Self::Closure(of_impl()?.0, Unsay::unsay(of_impl()?.1)?),
            "closure any" => Self::ClosureAny(of_impl()?.0, Unsay::unsay(of_impl()?.1)?),
            _ => return None,
        })
    }
}
