//! A [`Code`] as bytes, for a store on disk, and back. Numbers are LEB128 (signed ones zigzag),
//! lists have their length first. The format is the compiler's own: another compiler's bytes are
//! kept apart by the store's key, never read here.
//!
//! Every type is taken apart with all its fields named, so a new field doesn't compile until it is
//! written and read. Bytes that are no `Code` give `None`; whether one holds together is
//! [`Code::check`]'s to say.

use velt_vir::vir::{CAbi, CParam, CRet, ExternFn, Ty};

use super::stored::{Place, Stored, StoredReloc, StoredSite, To, Uses};
use super::{
    Code, CodeData, CodeLines, CodePosition, CodeReloc, CodeUnwind, Hole, Placed, SharedStatic,
    Target, TypeName,
};

impl Code {
    /// Its bytes; `None` for one that uses something no native program has.
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(self.bytes.len() + 256);
        self.put(&mut out)?;
        Some(out)
    }

    /// The `Code` of [`Self::to_bytes`]' bytes, all of them.
    pub fn from_bytes(bytes: &[u8]) -> Option<Code> {
        let mut from = bytes;
        let code = Code::get(&mut from)?;
        from.is_empty().then_some(code)
    }
}

impl Stored {
    /// Its bytes; `None` for one that uses something no native program has.
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(self.bytes.len() + 256);
        self.put(&mut out)?;
        Some(out)
    }

    /// The `Stored` of [`Self::to_bytes`]' bytes, all of them.
    pub fn from_bytes(bytes: &[u8]) -> Option<Stored> {
        let mut from = bytes;
        let stored = Stored::get(&mut from)?;
        from.is_empty().then_some(stored)
    }
}

trait Item: Sized {
    /// `None`: it has no bytes.
    fn put(&self, out: &mut Vec<u8>) -> Option<()>;
    fn get(from: &mut &[u8]) -> Option<Self>;
}

fn take<'a>(from: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (taken, rest) = from.split_at_checked(n)?;
    *from = rest;
    Some(taken)
}

impl Item for u64 {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        let mut n = *self;
        while n >= 0x80 {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
        Some(())
    }
    fn get(from: &mut &[u8]) -> Option<u64> {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = take(from, 1)?[0];
            let bits = u64::from(byte & 0x7f);
            if (bits << shift) >> shift != bits {
                return None;
            }
            n |= bits << shift;
            if byte < 0x80 {
                return Some(n);
            }
        }
        None
    }
}

impl Item for i64 {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        (((self << 1) ^ (self >> 63)) as u64).put(out)
    }
    fn get(from: &mut &[u8]) -> Option<i64> {
        let n = u64::get(from)?;
        Some((n >> 1) as i64 ^ -((n & 1) as i64))
    }
}

/// Numbers that go through `u64`.
macro_rules! number {
    ($($t:ty),*) => {$(
        impl Item for $t {
            fn put(&self, out: &mut Vec<u8>) -> Option<()> {
                u64::from(*self).put(out)
            }
            fn get(from: &mut &[u8]) -> Option<$t> {
                u64::get(from)?.try_into().ok()
            }
        }
    )*};
}
number!(u32, u8);

impl Item for i32 {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        i64::from(*self).put(out)
    }
    fn get(from: &mut &[u8]) -> Option<i32> {
        i64::get(from)?.try_into().ok()
    }
}

impl Item for bool {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        u8::from(*self).put(out)
    }
    fn get(from: &mut &[u8]) -> Option<bool> {
        match u8::get(from)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

/// Bytes as they are, after their length.
struct Raw(Vec<u8>);

fn put_raw(bytes: &[u8], out: &mut Vec<u8>) -> Option<()> {
    (bytes.len() as u64).put(out)?;
    out.extend_from_slice(bytes);
    Some(())
}

impl Item for Raw {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        put_raw(&self.0, out)
    }
    fn get(from: &mut &[u8]) -> Option<Raw> {
        let len = usize::try_from(u64::get(from)?).ok()?;
        Some(Raw(take(from, len)?.to_vec()))
    }
}

impl Item for String {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        put_raw(self.as_bytes(), out)
    }
    fn get(from: &mut &[u8]) -> Option<String> {
        String::from_utf8(Raw::get(from)?.0).ok()
    }
}

impl<T: Item> Item for Option<T> {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        self.is_some().put(out)?;
        self.as_ref().map_or(Some(()), |v| v.put(out))
    }
    fn get(from: &mut &[u8]) -> Option<Option<T>> {
        Some(match bool::get(from)? {
            true => Some(T::get(from)?),
            false => None,
        })
    }
}

impl<T: Item> Item for Vec<T> {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        (self.len() as u64).put(out)?;
        self.iter().try_for_each(|v| v.put(out))
    }
    fn get(from: &mut &[u8]) -> Option<Vec<T>> {
        let len = usize::try_from(u64::get(from)?).ok()?;
        // Each item is a byte at least: a length past the end asks for no memory.
        let mut list = Vec::with_capacity(len.min(from.len()));
        for _ in 0..len {
            list.push(T::get(from)?);
        }
        Some(list)
    }
}

impl<A: Item, B: Item> Item for (A, B) {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        self.0.put(out)?;
        self.1.put(out)
    }
    fn get(from: &mut &[u8]) -> Option<(A, B)> {
        Some((A::get(from)?, B::get(from)?))
    }
}

/// A struct whose fields are items, in the order given; `raw` ones are bytes.
macro_rules! fields {
    ($t:ident { $($raw:ident),*; $($f:ident),* }) => {
        impl Item for $t {
            fn put(&self, out: &mut Vec<u8>) -> Option<()> {
                let $t { $($raw,)* $($f),* } = self;
                $(put_raw($raw, out)?;)*
                $($f.put(out)?;)*
                Some(())
            }
            fn get(from: &mut &[u8]) -> Option<$t> {
                $(let $raw = Raw::get(from)?.0;)*
                $(let $f = Item::get(from)?;)*
                Some($t { $($raw,)* $($f),* })
            }
        }
    };
}

fields!(Stored { bytes; align, relocs, sites, seh_rets, unwind, lines, start, contained, uses });
fields!(StoredReloc { ; at, kind, addend, to });
fields!(StoredSite { ; ret_addr, pad, catch });
fields!(Place { ; file, line, col });
fields!(Uses { ; calls, addresses, extern_calls, extern_addresses, statics, returns });
fields!(CodeReloc { ; at, kind, addend, target });
fields!(CodeData { bytes; align, relocs });
fields!(SharedStatic { bytes; id, symbol, import, c_global, align });
fields!(CodeLines { ; files, sequence, entry, ranges, types });
fields!(Placed { bytes; holes });
fields!(TypeName { ; key, held });
fields!(CodePosition { ; before, below, column });
fields!(CAbi { ; params, ret, fixed });

impl Item for Code {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        let Code {
            shape,
            baseline,
            moves,
            line,
            bytes,
            align,
            relocs,
            symbols,
            shapes,
            externs,
            data,
            positions,
            shared,
            tables,
            unwind,
            sites,
            pad_returns,
            lines,
        } = self;
        shape.put(out)?;
        baseline.put(out)?;
        moves.put(out)?;
        line.put(out)?;
        put_raw(bytes, out)?;
        align.put(out)?;
        relocs.put(out)?;
        symbols.put(out)?;
        shapes.put(out)?;
        externs.put(out)?;
        data.put(out)?;
        positions.put(out)?;
        shared.put(out)?;
        (tables.len() as u64).put(out)?;
        tables.iter().try_for_each(|t| put_raw(t, out))?;
        unwind.put(out)?;
        sites.put(out)?;
        pad_returns.put(out)?;
        lines.put(out)
    }
    fn get(from: &mut &[u8]) -> Option<Code> {
        Some(Code {
            shape: Item::get(from)?,
            baseline: Item::get(from)?,
            moves: Item::get(from)?,
            line: Item::get(from)?,
            bytes: Raw::get(from)?.0,
            align: Item::get(from)?,
            relocs: Item::get(from)?,
            symbols: Item::get(from)?,
            shapes: Item::get(from)?,
            externs: Item::get(from)?,
            data: Item::get(from)?,
            positions: Item::get(from)?,
            shared: Item::get(from)?,
            tables: (Vec::<Raw>::get(from)?.into_iter()).map(|t| t.0).collect(),
            unwind: Item::get(from)?,
            sites: Item::get(from)?,
            pad_returns: Item::get(from)?,
            lines: Item::get(from)?,
        })
    }
}

impl Item for Target {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        let (kind, n) = match self {
            Target::Own(n) => (0u8, n),
            Target::Symbol(n) => (1, n),
            Target::Data(n) => (2, n),
            Target::Shared(n) => (3, n),
            Target::Table(n) => (4, n),
            Target::Position(n) => (7, n),
            Target::Lib(name) => {
                5u8.put(out)?;
                return name.put(out);
            }
            Target::Known(name) => {
                6u8.put(out)?;
                return name.put(out);
            }
        };
        kind.put(out)?;
        n.put(out)
    }
    fn get(from: &mut &[u8]) -> Option<Target> {
        Some(match u8::get(from)? {
            0 => Target::Own(Item::get(from)?),
            1 => Target::Symbol(Item::get(from)?),
            2 => Target::Data(Item::get(from)?),
            3 => Target::Shared(Item::get(from)?),
            4 => Target::Table(Item::get(from)?),
            5 => Target::Lib(Item::get(from)?),
            6 => Target::Known(Item::get(from)?),
            7 => Target::Position(Item::get(from)?),
            _ => return None,
        })
    }
}

impl Item for Hole {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        let (kind, n) = match *self {
            Hole::Address(n) => (0u8, i64::from(n)),
            Hole::File(n) => (1, n.into()),
            Hole::Own(n) => (2, n.into()),
            Hole::Type(n) => (3, n.into()),
            Hole::Ranges(n) => (4, n.into()),
            Hole::Line(n) => (5, n.into()),
            Hole::Down(n) => (6, n.into()),
            Hole::Up(n) => (7, n.into()),
        };
        kind.put(out)?;
        n.put(out)
    }
    fn get(from: &mut &[u8]) -> Option<Hole> {
        let (kind, n) = (u8::get(from)?, i64::get(from)?);
        let (place, line) = (u32::try_from(n).ok(), i32::try_from(n).ok());
        Some(match kind {
            0 => Hole::Address(place?),
            1 => Hole::File(place?),
            2 => Hole::Own(place?),
            3 => Hole::Type(place?),
            4 => Hole::Ranges(place?),
            5 => Hole::Line(line?),
            6 => Hole::Down(line?),
            7 => Hole::Up(line?),
            _ => return None,
        })
    }
}

/// As it is: a key is a hash.
impl Item for u128 {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        out.extend(self.to_le_bytes());
        Some(())
    }
    fn get(from: &mut &[u8]) -> Option<u128> {
        Some(u128::from_le_bytes(take(from, 16)?.try_into().ok()?))
    }
}

impl Item for To {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        let (kind, n) = match self {
            To::Own(at) => (0u8, *at),
            To::Ref(n) => (1, *n),
            To::Storage(n) => (2, *n),
            To::CLibrary(n) => (3, *n),
            To::Lib(name) => {
                4u8.put(out)?;
                return name.put(out);
            }
            To::Known(name) => {
                5u8.put(out)?;
                return name.put(out);
            }
            To::Resume => return 6u8.put(out),
            To::Raise => return 7u8.put(out),
            To::Slot => return 8u8.put(out),
        };
        kind.put(out)?;
        n.put(out)
    }
    fn get(from: &mut &[u8]) -> Option<To> {
        Some(match u8::get(from)? {
            0 => To::Own(Item::get(from)?),
            1 => To::Ref(Item::get(from)?),
            2 => To::Storage(Item::get(from)?),
            3 => To::CLibrary(Item::get(from)?),
            4 => To::Lib(Item::get(from)?),
            5 => To::Known(Item::get(from)?),
            6 => To::Resume,
            7 => To::Raise,
            8 => To::Slot,
            _ => return None,
        })
    }
}

impl Item for CodeUnwind {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        let (kind, bytes) = match self {
            CodeUnwind::Cranelift(b) => (0u8, b),
            CodeUnwind::WindowsX64(b) => (1, b),
        };
        kind.put(out)?;
        put_raw(bytes, out)
    }
    fn get(from: &mut &[u8]) -> Option<CodeUnwind> {
        let kind = u8::get(from)?;
        let bytes = Raw::get(from)?.0;
        match kind {
            0 => Some(CodeUnwind::Cranelift(bytes)),
            1 => Some(CodeUnwind::WindowsX64(bytes)),
            _ => None,
        }
    }
}

impl Item for ExternFn {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        let ExternFn {
            symbol,
            params,
            ret,
            noreturn,
            host,
            c_decl,
            variadic,
            c_abi,
        } = self;
        // A WebAssembly import.
        if host.is_some() {
            return None;
        }
        symbol.put(out)?;
        params.put(out)?;
        ret.put(out)?;
        noreturn.put(out)?;
        c_decl.put(out)?;
        variadic.put(out)?;
        c_abi.put(out)
    }
    fn get(from: &mut &[u8]) -> Option<ExternFn> {
        Some(ExternFn {
            symbol: Item::get(from)?,
            params: Item::get(from)?,
            ret: Item::get(from)?,
            noreturn: Item::get(from)?,
            host: None,
            c_decl: Item::get(from)?,
            variadic: Item::get(from)?,
            c_abi: Item::get(from)?,
        })
    }
}

/// The types a signature can have, by their number here.
const TYPES: [Ty; 14] = [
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
    Ty::Unit,
];

impl Item for Ty {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        // An aggregate (a C struct returned in registers) is a number of one program.
        let at = TYPES.iter().position(|t| t == self)?;
        (at as u64).put(out)
    }
    fn get(from: &mut &[u8]) -> Option<Ty> {
        TYPES.get(usize::from(u8::get(from)?)).copied()
    }
}

impl Item for CParam {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        let (kind, size, align) = match self {
            CParam::Value => return 0u8.put(out),
            CParam::ByVal { size, align } => (1u8, size, align),
            CParam::Sret { size, align } => (2, size, align),
        };
        kind.put(out)?;
        size.put(out)?;
        align.put(out)
    }
    fn get(from: &mut &[u8]) -> Option<CParam> {
        let kind = u8::get(from)?;
        if kind == 0 {
            return Some(CParam::Value);
        }
        let (size, align) = Item::get(from)?;
        match kind {
            1 => Some(CParam::ByVal { size, align }),
            2 => Some(CParam::Sret { size, align }),
            _ => None,
        }
    }
}

impl Item for CRet {
    fn put(&self, out: &mut Vec<u8>) -> Option<()> {
        matches!(self, CRet::Words).put(out)
    }
    fn get(from: &mut &[u8]) -> Option<CRet> {
        Some(match bool::get(from)? {
            true => CRet::Words,
            false => CRet::Value,
        })
    }
}
