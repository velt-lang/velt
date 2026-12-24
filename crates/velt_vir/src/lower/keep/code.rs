//! A function's code in a book (book.rs): the bytes of its VIR, where layouts, functions, externs,
//! statics and debug types are rows (rows.rs), read back as this program's.

use super::read::Reader;
use super::rows::{Sink as _, Writer};
use crate::lower::record::Said;
use crate::lower::Cx;
use crate::simd::ExtSet;
use crate::vir::*;

/// What code is written to.
pub(in crate::lower) struct Out<'o, 'h> {
    pub cx: &'o mut Cx<'h>,
    pub w: &'o mut Writer,
    pub bytes: Vec<u8>,
}

/// What code is read from.
pub(in crate::lower) struct In<'i, 'h> {
    pub cx: &'i mut Cx<'h>,
    pub reader: &'i mut Reader,
    pub bytes: &'i [u8],
    /// The last source file read, by its row: most places of a function are in one.
    pub file: Option<(u32, u32)>,
}

impl Out<'_, '_> {
    fn number(&mut self, mut n: u128) {
        while n > 0x7f {
            self.bytes.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.bytes.push(n as u8);
    }

    /// Something that is a row; `None` when it has no form in other programs.
    fn row(&mut self, s: &Said) -> Option<()> {
        let row = self.cx.write_said(s, self.w);
        if row.is_none() && std::env::var_os("VELT_KEEP_TRACE").is_some() {
            let why = match s {
                Said::Extern(e) => self.cx.externs[e.0 as usize].symbol.clone(),
                Said::Static(e) => format!("{:?}", self.cx.statics[e.0 as usize]),
                s => format!("{s:?}"),
            };
            eprintln!("keep-code {}", why.chars().take(200).collect::<String>());
        }
        self.number(row?.into());
        Some(())
    }
}

impl In<'_, '_> {
    /// A number of up to 63 bits, as almost all are.
    #[inline]
    fn small(&mut self) -> Option<u64> {
        let (&b, rest) = self.bytes.split_first()?;
        if b & 0x80 == 0 {
            self.bytes = rest;
            return Some(b.into());
        }
        let (mut n, mut shift, mut rest) = (u64::from(b & 0x7f), 7, rest);
        while shift < 63 {
            let (&b, more) = rest.split_first()?;
            rest = more;
            n |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                self.bytes = rest;
                return Some(n);
            }
            shift += 7;
        }
        self.number()?.try_into().ok()
    }

    #[cold]
    fn number(&mut self) -> Option<u128> {
        let (mut n, mut shift) = (0u128, 0);
        loop {
            let (&b, rest) = self.bytes.split_first()?;
            self.bytes = rest;
            n |= u128::from(b & 0x7f).checked_shl(shift)?;
            if b & 0x80 == 0 {
                return Some(n);
            }
            shift += 7;
        }
    }

    fn row(&mut self) -> Option<Said> {
        let row = u32::get(self)?;
        self.reader.said(self.cx, row)
    }
}

/// VIR as bytes.
pub(in crate::lower) trait Code: Sized {
    fn put(&self, o: &mut Out) -> Option<()>;
    fn get(i: &mut In) -> Option<Self>;
}

macro_rules! numbers {
    ($($t:ty)*) => {$(
        impl Code for $t {
            fn put(&self, o: &mut Out) -> Option<()> {
                o.number((*self).into());
                Some(())
            }

            fn get(i: &mut In) -> Option<Self> {
                i.small()?.try_into().ok()
            }
        }
    )*};
}
numbers! { u8 u32 u64 }

impl Code for i128 {
    fn put(&self, o: &mut Out) -> Option<()> {
        // Its sign last: small numbers of either are short.
        o.number((*self << 1 ^ *self >> 127) as u128);
        Some(())
    }

    fn get(i: &mut In) -> Option<Self> {
        let bytes = i.bytes;
        let n = match i.small() {
            Some(n) => n.into(),
            None => {
                i.bytes = bytes;
                i.number()?
            }
        };
        Some((n >> 1) as i128 ^ -((n & 1) as i128))
    }
}

impl Code for bool {
    fn put(&self, o: &mut Out) -> Option<()> {
        u32::from(*self).put(o)
    }

    fn get(i: &mut In) -> Option<Self> {
        Some(u32::get(i)? != 0)
    }
}

impl Code for f64 {
    fn put(&self, o: &mut Out) -> Option<()> {
        self.to_bits().put(o)
    }

    fn get(i: &mut In) -> Option<Self> {
        u64::get(i).map(f64::from_bits)
    }
}

impl Code for String {
    fn put(&self, o: &mut Out) -> Option<()> {
        o.w.text(self).put(o)
    }

    fn get(i: &mut In) -> Option<Self> {
        let text = u32::get(i)?;
        i.reader.text(text).map(str::to_string)
    }
}

impl<T: Code> Code for Option<T> {
    fn put(&self, o: &mut Out) -> Option<()> {
        self.is_some().put(o)?;
        self.as_ref().map_or(Some(()), |t| t.put(o))
    }

    fn get(i: &mut In) -> Option<Self> {
        Some(match bool::get(i)? {
            true => Some(T::get(i)?),
            false => None,
        })
    }
}

impl<T: Code> Code for Vec<T> {
    fn put(&self, o: &mut Out) -> Option<()> {
        (self.len() as u32).put(o)?;
        self.iter().try_for_each(|t| t.put(o))
    }

    fn get(i: &mut In) -> Option<Self> {
        let n = u32::get(i)? as usize;
        // Not more room than what is left could fill.
        let mut out = Vec::with_capacity(n.min(i.bytes.len()));
        for _ in 0..n {
            out.push(T::get(i)?);
        }
        Some(out)
    }
}

impl<A: Code, B: Code> Code for (A, B) {
    fn put(&self, o: &mut Out) -> Option<()> {
        self.0.put(o)?;
        self.1.put(o)
    }

    fn get(i: &mut In) -> Option<Self> {
        Some((A::get(i)?, B::get(i)?))
    }
}

/// Numbers of the function itself.
macro_rules! own {
    ($($t:ident)*) => {$(
        impl Code for $t {
            fn put(&self, o: &mut Out) -> Option<()> {
                self.0.put(o)
            }

            fn get(i: &mut In) -> Option<Self> {
                u32::get(i).map($t)
            }
        }
    )*};
}
own! { Local BlockId }

/// Numbers of the program, by what they are.
macro_rules! rows {
    ($($t:ident $said:ident)*) => {$(
        impl Code for $t {
            fn put(&self, o: &mut Out) -> Option<()> {
                o.row(&Said::$said(*self))
            }

            fn get(i: &mut In) -> Option<Self> {
                match i.row()? {
                    Said::$said(id) => Some(id),
                    _ => None,
                }
            }
        }
    )*};
}
rows! { AggId Agg FuncId Func ExternId Extern StaticId Static DebugTyId Debug }

/// The number of `name` among `names`.
const fn at(names: &[&str], name: &str) -> u32 {
    let mut i = 0;
    while i < names.len() {
        let (a, b) = (names[i].as_bytes(), name.as_bytes());
        let mut k = 0;
        while k < a.len() && k < b.len() && a[k] == b[k] {
            k += 1;
        }
        if k == a.len() && k == b.len() {
            return i as u32;
        }
        i += 1;
    }
    panic!("not one of them")
}

/// Structs and enums with their fields: one left out doesn't compile.
macro_rules! code {
    ($(struct $s:ident { $($f:ident)* })* $(enum $e:ident { $($v:ident { $($at:tt $x:ident),* })* })*) => {
        $(impl Code for $s {
            fn put(&self, o: &mut Out) -> Option<()> {
                let $s { $($f),* } = self;
                $($f.put(o)?;)*
                Some(())
            }

            fn get(i: &mut In) -> Option<Self> {
                Some($s { $($f: Code::get(i)?),* })
            }
        })*
        $(impl Code for $e {
            fn put(&self, o: &mut Out) -> Option<()> {
                const NAMES: &[&str] = &[$(stringify!($v)),*];
                match self {
                    $($e::$v { $($at: $x),* } => {
                        const { at(NAMES, stringify!($v)) }.put(o)?;
                        $($x.put(o)?;)*
                    })*
                }
                Some(())
            }

            fn get(i: &mut In) -> Option<Self> {
                const NAMES: &[&str] = &[$(stringify!($v)),*];
                let n = u32::get(i)?;
                $(if n == const { at(NAMES, stringify!($v)) } {
                    return Some($e::$v { $($at: Code::get(i)?),* });
                })*
                None
            }
        })*
    };
}

code! {
    struct LocalDecl { ty name debug lent counts_live }
    struct LocalDebug { decl end ty by_ref param }
    struct Place { local proj }
    struct BasicBlock { stmts term }
    struct ParamAttrs { noalias readonly frozen nonnull dereferenceable }

    enum Ty {
        U64 {} Ptr {} Agg { 0 a } Bool {} U32 {} I64 {} F64 {} I32 {} U8 {} Unit {} I8 {} I16 {}
        U16 {} F32 {} V128 {}
    }
    enum Proj { Field { 0 a } Deref { 0 a } Cast { 0 a } }
    enum Const {
        Int { 0 a } Float { 0 a } Bool { 0 a } Unit {} Static { 0 a } Func { 0 a } Extern { 0 a }
    }
    enum Operand { Copy { 0 a } Const { 0 a, 1 b } }
    enum UnOp { Neg {} Not {} BitNot {} }
    enum BinOp {
        Add {} Sub {} Mul {} Div {} Rem {} BitAnd {} BitOr {} BitXor {} Shl {} Shr {} UShr {}
        Eq {} Ne {} Lt {} Le {} Gt {} Ge {} PtrAdd {}
    }
    enum Rvalue {
        Use { 0 a } Unary { 0 a, 1 b } Binary { 0 a, 1 b, 2 c } Cast { 0 a, 1 b } AddrOf { 0 a }
        Aggregate { 0 a, 1 b } Intrinsic { 0 a, 1 b }
    }
    enum Stmt {
        Assign { 0 a, 1 b } MemCopy { dst dst, src src, size size }
        MemCopyDyn { dst dst, src src, len len, overlapping overlapping }
        MemSet { dst dst, byte byte, len len } Nop {}
    }
    enum Callee {
        Func { 0 a } Extern { 0 a } Ptr { target target, params params, ret ret }
    }
    enum Terminator {
        Goto { 0 a } Branch { cond cond, then then, els els }
        Switch { value value, cases cases, default default } Return { 0 a }
        Call { callee callee, args args, dest dest, next next, unwind unwind } Unreachable {}
    }
    enum Linkage { Export {} Internal {} Import {} }
    enum Inline { Default {} Always {} Never {} }
    enum Intrinsic { Math { 0 a } TruncI64 { f32 f32 } }
}

impl Code for crate::math::MathOp {
    fn put(&self, o: &mut Out) -> Option<()> {
        (*self as u32).put(o)
    }

    fn get(i: &mut In) -> Option<Self> {
        let n = u32::get(i)?;
        let op = (Self::ALL.iter().copied()).find(|op| *op as u32 == n)?;
        // The program declares its extern (vir.rs invariant 12).
        let (params, ret) = op.signature();
        i.cx.extern_sym(op.symbol(), params.to_vec(), ret, false);
        Some(op)
    }
}

impl Code for SrcLoc {
    fn put(&self, o: &mut Out) -> Option<()> {
        o.row(&Said::File(self.file))?;
        self.line.put(o)?;
        self.col.put(o)
    }

    fn get(i: &mut In) -> Option<Self> {
        let row = u32::get(i)?;
        let file = match i.file {
            Some((r, file)) if r == row => file,
            _ => match i.reader.said(i.cx, row)? {
                Said::File(file) => file,
                _ => return None,
            },
        };
        i.file = Some((row, file));
        Some(SrcLoc {
            file,
            line: u32::get(i)?,
            col: u32::get(i)?,
        })
    }
}

impl Code for Function {
    fn put(&self, o: &mut Out) -> Option<()> {
        let Function {
            symbol,
            params,
            ret,
            locals,
            blocks,
            linkage,
            locs,
            param_attrs,
            is_poll,
            target,
            baseline,
            cold,
            rare,
            inline,
            inline_calls,
            stops_unwind,
            c_abi,
        } = self;
        // What C calls, or runs before the CPU is known, is made anew.
        if c_abi.is_some() || *stops_unwind || *baseline || *target != ExtSet::NONE {
            return None;
        }
        symbol.put(o)?;
        params.put(o)?;
        ret.put(o)?;
        locals.put(o)?;
        blocks.put(o)?;
        linkage.put(o)?;
        locs.put(o)?;
        param_attrs.put(o)?;
        is_poll.put(o)?;
        cold.put(o)?;
        rare.put(o)?;
        inline.put(o)?;
        inline_calls.put(o)
    }

    fn get(i: &mut In) -> Option<Self> {
        let (symbol, params, ret) = (Code::get(i)?, Code::get(i)?, Code::get(i)?);
        let (locals, blocks) = (Code::get(i)?, Code::get(i)?);
        let linkage = Code::get(i)?;
        Some(Function {
            locals,
            blocks,
            locs: Code::get(i)?,
            param_attrs: Code::get(i)?,
            is_poll: Code::get(i)?,
            cold: Code::get(i)?,
            rare: Code::get(i)?,
            inline: Code::get(i)?,
            inline_calls: Code::get(i)?,
            ..Function::new(symbol, params, ret, linkage)
        })
    }
}
