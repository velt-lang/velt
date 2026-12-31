//! A compact binary form of a lowered program ([`encode`], [`decode`]), for another process of the same
//! executable: what one lowered and optimized, the other makes machine code of. It has no version: the
//! caller answers for the executable being the same.
//!
//! - Integers as LEB128 varints, strings as their length and bytes, an enum as a tag byte and its
//!   fields, `Vec` as its length and elements. Every type is written out field by field (the macros
//!   destructure each value), so a field added to VIR fails to compile until it is encoded too.
//! - A source location that is the one written before it is one byte. A function's (`Function::locs`) are
//!   written as runs of the same one: most statements are of the line of the one before.
//! - A place without a path is one number.
//! - Cut or damaged bytes decode to `None`, never a panic, and take no more memory than bytes that are
//!   whole: the first problem empties the [`Reader`], and everything after it decodes as zeros. Damage can
//!   still give another program (a bit of a number): the caller keeps a checksum.

mod locals;
mod packs;
#[cfg(test)]
mod tests;

use super::*;
use crate::math::MathOp;
use crate::simd::{Ext, ExtSet};

/// About what a function takes, in bytes, with its part of the program's tables.
pub(super) const FUNCTION: usize = 640;

/// The most memory a list takes before its elements are read, in bytes: it grows as they come.
const RESERVE: usize = 1 << 20;

/// The program's bytes.
pub fn encode(program: &Program) -> Vec<u8> {
    written(program, false)
}

/// The program [`encode`] made `bytes` of; `None` when they are not a whole one.
pub fn decode(bytes: &[u8]) -> Option<Program> {
    read(bytes, false)
}

/// [`encode`] with every body as [`Function::pack`] keeps it, after its length: one that is put away is
/// copied, and [`decode_packed`] reads none.
pub fn encode_packed(program: &Program) -> Vec<u8> {
    written(program, true)
}

/// The program [`encode_packed`] made `bytes` of, its bodies put away; `None` when they are not a whole
/// one. A body is read when it is taken out, and must be right then: the caller has compared a checksum.
pub fn decode_packed(bytes: &[u8]) -> Option<Program> {
    read(bytes, true)
}

fn written(program: &Program, packs: bool) -> Vec<u8> {
    let mut w = Writer {
        out: Vec::with_capacity(program.funcs.len() * FUNCTION),
        last: None,
        packs,
    };
    program.enc(&mut w);
    w.out
}

fn read(bytes: &[u8], packs: bool) -> Option<Program> {
    let mut r = Reader::new(bytes);
    r.packs = packs;
    let mut program = Program::dec(&mut r);
    if packs {
        let block = r.bodies.into();
        (program.funcs.iter_mut()).for_each(|f| f.packed.lies_in(&block));
    }
    (!r.failed && r.bytes.is_empty()).then_some(program)
}

/// Adds `f`'s locals, blocks and places to `to` ([`Packer`]).
pub(super) fn encode_body(f: &Function, to: &mut Vec<u8>) {
    let mut w = Writer {
        out: std::mem::take(to),
        last: None,
        packs: false,
    };
    f.locals.enc(&mut w);
    f.blocks.enc(&mut w);
    enc_locs(&f.locs, &mut w);
    *to = w.out;
}

/// What [`encode_body`] wrote.
pub(super) fn decode_body(packed: &Packed) -> Option<Body> {
    let mut r = Reader::new(packed.bytes());
    let body = (Codec::dec(&mut r), Codec::dec(&mut r), dec_locs(&mut r));
    (!r.failed && r.bytes.is_empty()).then_some(body)
}

type Body = (Vec<LocalDecl>, Vec<BasicBlock>, Vec<Vec<Option<SrcLoc>>>);

/// [`Function::locs`]: each block's number of them, and before the first of a run how long it is, over
/// the ends of blocks too, and which.
fn enc_locs(locs: &[Vec<Option<SrcLoc>>], w: &mut Writer) {
    w.int(locs.len() as u64);
    let mut left = 0;
    for (b, block) in locs.iter().enumerate() {
        w.int(block.len() as u64);
        let mut at = 0;
        while let Some(loc) = block.get(at) {
            if left == 0 {
                left = run_of(locs, b, at);
                w.int(left as u64);
                loc.enc(w);
            }
            let here = left.min(block.len() - at);
            (at, left) = (at + here, left - here);
        }
    }
}

/// How many in a row are the one block `b` has at `at`.
fn run_of(locs: &[Vec<Option<SrcLoc>>], b: usize, at: usize) -> usize {
    let loc = locs[b][at];
    let mut n = 0;
    let mut rest = &locs[b][at..];
    for next in &locs[b + 1..] {
        match rest.iter().position(|l| *l != loc) {
            Some(end) => return n + end,
            None => n += rest.len(),
        }
        rest = next;
    }
    n + rest.iter().position(|l| *l != loc).unwrap_or(rest.len())
}

/// What [`enc_locs`] wrote. There is one for each statement and each block's end, which take a byte each
/// at least: more of them than there were bytes can't be true.
fn dec_locs(r: &mut Reader) -> Vec<Vec<Option<SrcLoc>>> {
    let blocks = r.length();
    let mut out = Vec::with_capacity(blocks.min(RESERVE / size_of::<Vec<Option<SrcLoc>>>()));
    let (mut left, mut loc) = (0, None);
    for _ in 0..blocks {
        let n = r.counted();
        let mut block = Vec::with_capacity(n);
        while block.len() < n {
            if left == 0 {
                (left, loc) = (usize::try_from(r.int()).unwrap_or(0), Codec::dec(r));
                if left == 0 || r.failed {
                    r.fail();
                    return vec![];
                }
            }
            let here = left.min(n - block.len());
            block.resize(block.len() + here, loc);
            left -= here;
        }
        out.push(block);
    }
    if left > 0 {
        r.fail();
    }
    out
}

struct Writer {
    out: Vec<u8>,
    last: Option<SrcLoc>,
    /// Bodies are written apart ([`encode_packed`]).
    packs: bool,
}

struct Reader<'a> {
    bytes: &'a [u8],
    /// How many more things that are no bytes of their own may come ([`Reader::counted`]).
    uncounted: usize,
    last: Option<SrcLoc>,
    failed: bool,
    packs: bool,
    /// The bodies read apart, one after the other.
    bodies: Vec<u8>,
}

impl Writer {
    fn int(&mut self, mut n: u64) {
        while n >= 0x80 {
            self.out.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.out.push(n as u8);
    }
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader {
            bytes,
            uncounted: bytes.len(),
            last: None,
            failed: false,
            packs: false,
            bodies: vec![],
        }
    }
    fn fail(&mut self) {
        self.failed = true;
        self.bytes = &[];
    }
    #[inline]
    fn byte(&mut self) -> u8 {
        match self.bytes.split_first() {
            Some((b, rest)) => {
                self.bytes = rest;
                *b
            }
            None => {
                self.fail();
                0
            }
        }
    }
    #[inline]
    fn int(&mut self) -> u64 {
        let first = self.byte();
        if first < 0x80 {
            return u64::from(first);
        }
        let mut n = u64::from(first & 0x7f);
        for shift in (7..64).step_by(7) {
            let b = self.byte();
            // The tenth byte has the one bit that is left.
            if shift == 63 && b > 1 {
                break;
            }
            n |= u64::from(b & 0x7f) << shift;
            if b < 0x80 {
                return n;
            }
        }
        self.fail();
        0
    }
    /// A length: of bytes, or of a list, whose elements are a byte each at least. One that is more than
    /// what is left can't be true.
    fn length(&mut self) -> usize {
        let n = self.int();
        match usize::try_from(n) {
            Ok(n) if n <= self.bytes.len() => n,
            _ => {
                self.fail();
                0
            }
        }
    }
    /// A number of things each of which stands for a byte read already: all of them together are no more
    /// than there were bytes.
    fn counted(&mut self) -> usize {
        let n = usize::try_from(self.int()).unwrap_or(usize::MAX);
        match self.uncounted.checked_sub(n) {
            Some(left) => {
                self.uncounted = left;
                n
            }
            None => {
                self.fail();
                0
            }
        }
    }
    fn take(&mut self, n: usize) -> &'a [u8] {
        match self.bytes.split_at_checked(n) {
            Some((taken, rest)) => {
                self.bytes = rest;
                taken
            }
            None => {
                self.fail();
                &[]
            }
        }
    }
}

/// A type's encoding. What a failed [`Reader`] gives is a value of some kind, and dropped.
trait Codec: Sized {
    fn enc(&self, w: &mut Writer);
    fn dec(r: &mut Reader) -> Self;
}

impl Codec for u64 {
    #[inline]
    fn enc(&self, w: &mut Writer) {
        w.int(*self);
    }
    #[inline]
    fn dec(r: &mut Reader) -> Self {
        r.int()
    }
}

impl Codec for u32 {
    #[inline]
    fn enc(&self, w: &mut Writer) {
        w.int(u64::from(*self));
    }
    #[inline]
    fn dec(r: &mut Reader) -> Self {
        u32::try_from(r.int()).unwrap_or_else(|_| {
            r.fail();
            0
        })
    }
}

impl Codec for i64 {
    fn enc(&self, w: &mut Writer) {
        i128::from(*self).enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        i64::try_from(i128::dec(r)).unwrap_or_else(|_| {
            r.fail();
            0
        })
    }
}

macro_rules! ids {
    ($($t:ident),*) => {$(
        impl Codec for $t {
            #[inline]
            fn enc(&self, w: &mut Writer) { self.0.enc(w); }
            #[inline]
            fn dec(r: &mut Reader) -> Self { $t(u32::dec(r)) }
        }
    )*};
}
ids!(FuncId, ExternId, StaticId, AggId, BlockId, Local, DebugTyId);

impl Codec for bool {
    #[inline]
    fn enc(&self, w: &mut Writer) {
        w.out.push(u8::from(*self));
    }
    #[inline]
    fn dec(r: &mut Reader) -> Self {
        match r.byte() {
            0 => false,
            1 => true,
            _ => {
                r.fail();
                false
            }
        }
    }
}

impl Codec for i128 {
    fn enc(&self, w: &mut Writer) {
        // Signs last, so small numbers of either are short.
        let n = ((*self << 1) ^ (*self >> 127)) as u128;
        match u64::try_from(n) {
            Ok(n) if n < u64::MAX => w.int(n),
            _ => {
                w.int(u64::MAX);
                w.out.extend(n.to_le_bytes());
            }
        }
    }
    fn dec(r: &mut Reader) -> Self {
        let n = match r.int() {
            u64::MAX => u128::from_le_bytes(r.take(16).try_into().unwrap_or_default()),
            n => u128::from(n),
        };
        (n >> 1) as i128 ^ -((n & 1) as i128)
    }
}

impl Codec for u128 {
    fn enc(&self, w: &mut Writer) {
        w.out.extend(self.to_le_bytes());
    }
    fn dec(r: &mut Reader) -> Self {
        u128::from_le_bytes(r.take(16).try_into().unwrap_or_default())
    }
}

impl Codec for Int {
    fn enc(&self, w: &mut Writer) {
        self.get().enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        // Damaged bytes only: no constant has more.
        Int::of(i128::dec(r)).unwrap_or_else(|| {
            r.fail();
            Int::new(0)
        })
    }
}

impl Codec for f64 {
    fn enc(&self, w: &mut Writer) {
        w.out.extend(self.to_bits().to_le_bytes());
    }
    fn dec(r: &mut Reader) -> Self {
        f64::from_bits(u64::from_le_bytes(r.take(8).try_into().unwrap_or_default()))
    }
}

fn enc_text(text: &str, w: &mut Writer) {
    w.int(text.len() as u64);
    w.out.extend(text.as_bytes());
}

impl Codec for String {
    fn enc(&self, w: &mut Writer) {
        enc_text(self, w);
    }
    fn dec(r: &mut Reader) -> Self {
        let n = r.length();
        match std::str::from_utf8(r.take(n)) {
            Ok(text) => text.into(),
            Err(_) => {
                r.fail();
                String::new()
            }
        }
    }
}

impl<T: Codec> Codec for Vec<T> {
    fn enc(&self, w: &mut Writer) {
        w.int(self.len() as u64);
        for v in self {
            v.enc(w);
        }
    }
    fn dec(r: &mut Reader) -> Self {
        let n = r.length();
        let mut out = Vec::with_capacity(n.min(RESERVE / size_of::<T>().max(1)));
        for _ in 0..n {
            out.push(T::dec(r));
            if r.failed {
                break;
            }
        }
        out
    }
}

/// Its local's number twice, and one more where a path follows.
impl Codec for Place {
    #[inline]
    fn enc(&self, w: &mut Writer) {
        let Place { local, proj } = self;
        w.int(u64::from(local.0) << 1 | u64::from(!proj.is_empty()));
        if !proj.is_empty() {
            proj.enc(w);
        }
    }
    #[inline]
    fn dec(r: &mut Reader) -> Self {
        let n = r.int();
        let local = u32::try_from(n >> 1).unwrap_or_else(|_| {
            r.fail();
            0
        });
        Place {
            local: Local(local),
            proj: match n & 1 {
                0 => ProjPath::new(),
                _ => ProjPath::dec(r),
            },
        }
    }
}

/// As the list of its steps.
impl Codec for ProjPath {
    fn enc(&self, w: &mut Writer) {
        w.int(self.len() as u64);
        for step in self {
            step.enc(w);
        }
    }
    #[inline]
    fn dec(r: &mut Reader) -> Self {
        match r.length() {
            0 => ProjPath::new(),
            1 => ProjPath::one(Proj::dec(r)),
            n => {
                let mut steps = Vec::with_capacity(n.min(RESERVE / size_of::<Proj>()));
                while steps.len() < n && !r.failed {
                    steps.push(Proj::dec(r));
                }
                steps.into()
            }
        }
    }
}

impl<T: Codec> Codec for Option<T> {
    fn enc(&self, w: &mut Writer) {
        match self {
            None => w.out.push(0),
            Some(v) => {
                w.out.push(1);
                v.enc(w);
            }
        }
    }
    fn dec(r: &mut Reader) -> Self {
        bool::dec(r).then(|| T::dec(r))
    }
}

impl<T: Codec> Codec for Box<T> {
    fn enc(&self, w: &mut Writer) {
        (**self).enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        Box::new(T::dec(r))
    }
}

impl<A: Codec, B: Codec> Codec for (A, B) {
    fn enc(&self, w: &mut Writer) {
        self.0.enc(w);
        self.1.enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        let a = A::dec(r);
        (a, B::dec(r))
    }
}

impl Codec for SrcLoc {
    fn enc(&self, w: &mut Writer) {
        let SrcLoc { file, line, col } = *self;
        if w.last == Some(*self) {
            return w.out.push(0);
        }
        w.last = Some(*self);
        w.int(u64::from(file) + 1);
        line.enc(w);
        col.enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        let file = match (r.int(), r.last) {
            (0, Some(last)) => return last,
            (0, None) => {
                r.fail();
                0
            }
            (n, _) => u32::try_from(n - 1).unwrap_or_else(|_| {
                r.fail();
                0
            }),
        };
        let at = SrcLoc {
            file,
            line: u32::dec(r),
            col: u32::dec(r),
        };
        r.last = Some(at);
        at
    }
}

impl Codec for MathOp {
    fn enc(&self, w: &mut Writer) {
        let at = MathOp::ALL.iter().position(|op| op == self);
        w.out
            .push(at.expect("ICE: a math operation is none of all") as u8);
    }
    fn dec(r: &mut Reader) -> Self {
        let at = usize::from(r.byte());
        MathOp::ALL.get(at).copied().unwrap_or_else(|| {
            r.fail();
            MathOp::Sqrt
        })
    }
}

impl Codec for ExtSet {
    fn enc(&self, w: &mut Writer) {
        let on = Ext::ALL.iter().enumerate();
        w.int(on.fold(0, |n, (i, f)| n | u64::from(self.contains(*f)) << i));
    }
    fn dec(r: &mut Reader) -> Self {
        let on = r.int();
        if on.checked_shr(Ext::ALL.len() as u32).unwrap_or(0) != 0 {
            r.fail();
        }
        let all = Ext::ALL.iter().enumerate();
        all.fold(ExtSet::NONE, |s, (i, f)| match on >> i & 1 {
            1 => s.with(*f),
            _ => s,
        })
    }
}

macro_rules! structs {
    ($($t:ident { $($f:ident),* })*) => {$(
        impl Codec for $t {
            fn enc(&self, w: &mut Writer) {
                let $t { $($f),* } = self;
                $($f.enc(w);)*
            }
            fn dec(r: &mut Reader) -> Self {
                $(let $f = Codec::dec(r);)*
                $t { $($f),* }
            }
        }
    )*};
}

macro_rules! enums {
    ($($t:ident { $($n:literal $v:ident $(($($a:ident),*))? $({$($f:ident),*})?;)* })*) => {$(
        impl Codec for $t {
            fn enc(&self, w: &mut Writer) {
                match self {
                    $($t::$v $(($($a),*))? $({$($f),*})? => {
                        w.out.push($n);
                        $($($a.enc(w);)*)?
                        $($($f.enc(w);)*)?
                    })*
                }
            }
            fn dec(r: &mut Reader) -> Self {
                match r.byte() {
                    $($n => {
                        $($(let $a = Codec::dec(r);)*)?
                        $($(let $f = Codec::dec(r);)*)?
                        $t::$v $(($($a),*))? $({$($f),*})?
                    })*
                    _ => {
                        r.fail();
                        enums!(@zero r $t $($n $v $(($($a),*))? $({$($f),*})?;)*)
                    }
                }
            }
        }
    )*};
    // The first variant: what everything decodes as after a problem.
    (@zero $r:ident $t:ident $n:literal $v:ident $(($($a:ident),*))? $({$($f:ident),*})?; $($rest:tt)*) => {{
        $($(let $a = Codec::dec($r);)*)?
        $($(let $f = Codec::dec($r);)*)?
        $t::$v $(($($a),*))? $({$($f),*})?
    }};
}

structs! {
    Program { aggs, funcs, externs, statics, files, debug_types }
    AggLayout { name, size, align, fields }
    ParamAttrs { noalias, readonly, frozen, nonnull, dereferenceable }
    BasicBlock { stmts, term }
    PtrCallee { target, params, ret }
    ExternFn { symbol, params, ret, noreturn, host, c_decl, variadic, c_abi }
    CAbi { params, ret, fixed }
    HostImport { module, name, params, ret, is_async }
    LocalDebug { decl, end, ty, by_ref, param }
    DebugTy { key, name, kind }
    DebugField { name, index, ty }
    DebugVariant { name, view, fields }
}

/// (One whose body is put away is written as the one it is.)
macro_rules! function {
    ($($f:ident),*; $($body:ident),*) => {
        impl Codec for Function {
            fn enc(&self, w: &mut Writer) {
                if w.packs {
                    let Function { $($f,)* $($body: _,)* locs: _, packed: _ } = self;
                    $($f.enc(w);)*
                    packs::enc_apart(self, w);
                    return;
                }
                let whole = self.whole();
                let Function { $($f,)* $($body,)* locs, packed: _ } = &*whole;
                $($f.enc(w);)*
                $($body.enc(w);)*
                enc_locs(locs, w);
            }
            fn dec(r: &mut Reader) -> Self {
                $(let $f = Codec::dec(r);)*
                if r.packs {
                    let (locals, packed) = packs::dec_apart(r);
                    return Function { $($f,)* locals, blocks: vec![], locs: vec![], packed };
                }
                $(let $body = Codec::dec(r);)*
                Function { $($f,)* $($body,)* locs: dec_locs(r), packed: Packed::default() }
            }
        }
    };
}

function! {
    symbol, params, ret, linkage, param_attrs, is_poll, target, baseline, cold, rare, keeps_registers,
    inline, inline_calls, stops_unwind, called_by_name, c_abi;
    locals, blocks
}

impl Codec for StaticData {
    fn enc(&self, w: &mut Writer) {
        let StaticData {
            bytes,
            align,
            relocs,
            mutable,
            symbol,
            linkage,
            c_global,
            address_free,
            position,
            place,
        } = self;
        w.int(bytes.len() as u64);
        w.out.extend(bytes);
        align.enc(w);
        relocs.enc(w);
        mutable.enc(w);
        symbol.enc(w);
        linkage.enc(w);
        c_global.enc(w);
        address_free.enc(w);
        position.enc(w);
        place.enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        StaticData {
            bytes: {
                let n = r.length();
                r.take(n).to_vec()
            },
            align: Codec::dec(r),
            relocs: Codec::dec(r),
            mutable: Codec::dec(r),
            symbol: Codec::dec(r),
            linkage: Codec::dec(r),
            c_global: Codec::dec(r),
            address_free: Codec::dec(r),
            position: Codec::dec(r),
            place: Codec::dec(r),
        }
    }
}

enums! {
    Ty {
        0 I8; 1 I16; 2 I32; 3 I64; 4 U8; 5 U16; 6 U32; 7 U64; 8 F32; 9 F64; 10 Bool; 11 Ptr; 12 V128;
        13 Unit; 14 Agg(id);
    }
    Linkage { 0 Export; 1 Internal; 2 Import; }
    Inline { 0 Default; 1 Always; 2 Never; }
    Proj { 0 Field(n); 1 Deref(ty); 2 Cast(agg); }
    Const { 0 Unit; 1 Int(n); 2 Float(x); 3 Bool(b); 4 Static(id); 5 Func(id); 6 Extern(id); }
    Operand { 0 Copy(place); 1 Const(c, ty); }
    UnOp { 0 Neg; 1 Not; 2 BitNot; }
    BinOp {
        0 Add; 1 Sub; 2 Mul; 3 Div; 4 Rem; 5 BitAnd; 6 BitOr; 7 BitXor; 8 Shl; 9 Shr; 10 UShr; 11 Eq; 12 Ne;
        13 Lt; 14 Le; 15 Gt; 16 Ge; 17 PtrAdd;
    }
    Intrinsic { 0 Math(op); 1 TruncI64 { f32 }; }
    Rvalue {
        0 Use(v); 1 Unary(op, v); 2 Binary(op, a, b); 3 Cast(v, ty); 4 AddrOf(place); 5 Aggregate(agg, vs);
        6 Intrinsic(op, vs);
    }
    Stmt {
        0 Nop; 1 Assign(place, v); 2 MemCopy { dst, src, size }; 3 MemCopyDyn { dst, src, len, overlapping };
        4 MemSet { dst, byte, len };
    }
    Callee { 0 Func(id); 1 Extern(id); 2 Ptr(callee); }
    Terminator {
        0 Unreachable; 1 Goto(b); 2 Branch { cond, then, els }; 3 Switch { value, cases, default }; 4 Return(v);
        5 Call { callee, args, dest, next, unwind };
    }
    CParam { 0 Value; 1 ByVal { size, align }; 2 Sret { size, align }; }
    CRet { 0 Value; 1 Words; }
    HostValue {
        0 I8; 1 I16; 2 I32; 3 I64; 4 U8; 5 U16; 6 U32; 7 U64; 8 F64; 9 Bool; 10 Str; 11 Bytes; 12 ReadonlyBytes;
        13 Ref; 14 NullableRef; 15 Void;
    }
    DebugKind {
        0 Str; 1 Scalar(ty); 2 Array { elem }; 3 Struct { agg, fields }; 4 Class { obj, fields };
        5 Enum { members }; 6 Tagged { agg, variants }; 7 Option { inner, repr }; 8 Shared { boxed, inner };
        9 Opaque(ty);
    }
}
