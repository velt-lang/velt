//! The encoding of the values every saved type is made of: the scalars, strings, spans and ids,
//! and the standard containers of them. A hash map or set is written in the order of its keys'
//! encodings, so a unit's bytes do not depend on a table's iteration order.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{FileId, Span};

use super::content::Aside;
use super::{Codec, Reader, Writer};
use crate::hir::{DefId, LocalId, TyId};

impl Codec for bool {
    fn enc(&self, w: &mut Writer) {
        w.byte(u8::from(*self));
    }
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
    fn lists(&self, at: &str, out: &mut Vec<(String, usize)>) {
        out.push((format!("{at}?"), usize::from(*self)));
    }
}

impl Codec for u8 {
    fn enc(&self, w: &mut Writer) {
        w.byte(*self);
    }
    fn dec(r: &mut Reader) -> Self {
        r.byte()
    }
}

impl Codec for u16 {
    fn enc(&self, w: &mut Writer) {
        w.uint(u64::from(*self));
    }
    fn dec(r: &mut Reader) -> Self {
        let v = r.u32();
        u16::try_from(v).unwrap_or_else(|_| {
            r.fail_damaged();
            0
        })
    }
}

impl Codec for u32 {
    fn enc(&self, w: &mut Writer) {
        w.uint(u64::from(*self));
    }
    fn dec(r: &mut Reader) -> Self {
        r.u32()
    }
}

impl Codec for u64 {
    fn enc(&self, w: &mut Writer) {
        w.uint(*self);
    }
    fn dec(r: &mut Reader) -> Self {
        r.uint()
    }
}

impl Codec for usize {
    fn enc(&self, w: &mut Writer) {
        w.uint(*self as u64);
    }
    fn dec(r: &mut Reader) -> Self {
        let v = r.uint();
        usize::try_from(v).unwrap_or_else(|_| {
            r.fail();
            0
        })
    }
}

impl Codec for i64 {
    fn enc(&self, w: &mut Writer) {
        // Zigzag: small negative numbers stay short.
        w.uint(((*self << 1) ^ (*self >> 63)) as u64);
    }
    fn dec(r: &mut Reader) -> Self {
        let v = r.uint();
        ((v >> 1) as i64) ^ -((v & 1) as i64)
    }
}

/// As the `u128` it holds.
impl Codec for velt_common::U128 {
    fn enc(&self, w: &mut Writer) {
        self.get().enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        u128::dec(r).into()
    }
}

/// 128-bit integers (`hir::Lit::Int`, literal types' and C constants' values) as LEB128 too:
/// almost all are small.
impl Codec for u128 {
    fn enc(&self, w: &mut Writer) {
        let mut v = *self;
        while v >= 0x80 {
            w.out.push(v as u8 | 0x80);
            v >>= 7;
        }
        w.out.push(v as u8);
    }
    fn dec(r: &mut Reader) -> Self {
        let mut v = 0u128;
        let mut shift = 0;
        loop {
            let b = r.byte();
            if shift == 126 && b > 3 {
                r.fail();
                return 0;
            }
            v |= u128::from(b & 0x7f) << shift;
            if b < 0x80 {
                return v;
            }
            shift += 7;
        }
    }
}

impl Codec for i128 {
    fn enc(&self, w: &mut Writer) {
        (((*self << 1) ^ (*self >> 127)) as u128).enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        let v = u128::dec(r);
        ((v >> 1) as i128) ^ -((v & 1) as i128)
    }
}

impl Codec for f64 {
    fn enc(&self, w: &mut Writer) {
        w.out.extend_from_slice(&self.to_bits().to_le_bytes());
    }
    fn dec(r: &mut Reader) -> Self {
        let b = r.take(8);
        let mut a = [0u8; 8];
        if b.len() == 8 {
            a.copy_from_slice(b);
        }
        f64::from_bits(u64::from_le_bytes(a))
    }
}

impl Codec for String {
    fn enc(&self, w: &mut Writer) {
        w.uint(self.len() as u64);
        w.out.extend_from_slice(self.as_bytes());
    }
    fn dec(r: &mut Reader) -> Self {
        let n = r.len();
        let bytes = r.take(n);
        // Most of a unit's strings are short ASCII names: told so without the UTF-8 check's
        // call (std's unit decodes tens of thousands).
        if bytes.is_ascii() {
            // SAFETY: ASCII bytes are valid UTF-8.
            return unsafe { std::str::from_utf8_unchecked(bytes) }.to_owned();
        }
        match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => {
                r.fail();
                String::new()
            }
        }
    }
}

impl<T: Codec> Codec for std::rc::Rc<[T]> {
    fn enc(&self, w: &mut Writer) {
        w.uint(self.len() as u64);
        self.iter().for_each(|x| x.enc(w));
    }
    fn dec(r: &mut Reader) -> Self {
        Vec::dec(r).into()
    }
}

impl Codec for std::rc::Rc<str> {
    fn enc(&self, w: &mut Writer) {
        w.uint(self.len() as u64);
        w.out.extend_from_slice(self.as_bytes());
    }
    fn dec(r: &mut Reader) -> Self {
        String::dec(r).into()
    }
}

impl Codec for Span {
    fn enc(&self, w: &mut Writer) {
        if *self == Span::DUMMY || w.placeless {
            w.byte(0);
            return;
        }
        if w.places_near(*self) {
            return;
        }
        w.byte(1);
        w.file(self.file);
        w.uint(u64::from(self.lo));
        w.uint(u64::from(self.hi.wrapping_sub(self.lo)));
    }
    fn dec(r: &mut Reader) -> Self {
        match r.byte() {
            0 => Span::DUMMY,
            1 => {
                let file = r.file();
                let lo = r.u32();
                let len = r.u32();
                Span::new(file, lo, lo.wrapping_add(len))
            }
            _ => {
                r.fail();
                Span::DUMMY
            }
        }
    }
}

/// A file (a map key: `throws::FnSites::by_file`), through the unit's file table.
impl Codec for FileId {
    fn enc(&self, w: &mut Writer) {
        w.file(*self);
    }
    fn dec(r: &mut Reader) -> Self {
        r.file()
    }
}

/// Ids of a unit's own tables, stored as they are, or put aside (`content`).
macro_rules! ids {
    ($($t:ident $aside:ident),*) => {$(
        impl Codec for $t {
            fn enc(&self, w: &mut Writer) {
                if !w.puts_aside(Aside::$aside(*self)) {
                    w.uint(u64::from(self.0));
                }
            }
            fn dec(r: &mut Reader) -> Self {
                $t(r.u32())
            }
        }
    )*};
}
ids!(DefId Def, TyId Ty);

/// A variable's number in its own function.
impl Codec for LocalId {
    fn enc(&self, w: &mut Writer) {
        w.uint(u64::from(self.0));
    }
    fn dec(r: &mut Reader) -> Self {
        LocalId(r.u32())
    }
}

/// Its types as definitions, apart from its other numbers.
impl Codec for crate::hir::spread_lit::Plan {
    fn enc(&self, w: &mut Writer) {
        let mut rest = self.0.clone();
        let mut types = vec![];
        for i in crate::key_order::plan_types(self) {
            types.push(DefId(std::mem::take(&mut rest[i])));
        }
        rest.enc(w);
        types.enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        let mut all: Vec<u32> = Codec::dec(r);
        let types: Vec<DefId> = Codec::dec(r);
        for (i, d) in crate::key_order::plan_types(&all).into_iter().zip(types) {
            all[i] = d.0;
        }
        Self(all)
    }
}

/// A memo a unit keeps (`Ctx::js_api_modules`): as an `Option` of what it holds.
impl<T: Codec + Clone> Codec for std::cell::OnceCell<T> {
    fn enc(&self, w: &mut Writer) {
        self.get().cloned().enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        let cell = std::cell::OnceCell::new();
        if let Some(v) = Option::<T>::dec(r) {
            let _ = cell.set(v);
        }
        cell
    }
}

impl<T: Codec> Codec for Option<T> {
    fn enc(&self, w: &mut Writer) {
        match self {
            None => w.byte(0),
            Some(v) => {
                w.byte(1);
                v.enc(w);
            }
        }
    }
    fn dec(r: &mut Reader) -> Self {
        match r.byte() {
            0 => None,
            1 => Some(T::dec(r)),
            _ => {
                r.fail();
                None
            }
        }
    }
    fn lists(&self, at: &str, out: &mut Vec<(String, usize)>) {
        if let Some(v) = self {
            v.lists(at, out);
        }
    }
}

impl<const N: usize> Codec for [bool; N] {
    fn enc(&self, w: &mut Writer) {
        self.iter().for_each(|b| b.enc(w));
    }
    fn dec(r: &mut Reader) -> Self {
        std::array::from_fn(|_| bool::dec(r))
    }
}

/// Byte arrays (`hir::Intrinsic::SimdShuffle`'s lanes) as their bytes.
impl<const N: usize> Codec for [u8; N] {
    fn enc(&self, w: &mut Writer) {
        w.out.extend_from_slice(self);
    }
    fn dec(r: &mut Reader) -> Self {
        let mut a = [0u8; N];
        let b = r.take(N);
        if b.len() == N {
            a.copy_from_slice(b);
        }
        a
    }
}

impl<T: Codec> Codec for Box<T> {
    fn enc(&self, w: &mut Writer) {
        (**self).enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        r.enter();
        let v = Box::new(T::dec(r));
        r.leave();
        v
    }
    fn lists(&self, at: &str, out: &mut Vec<(String, usize)>) {
        (**self).lists(at, out);
    }
}

/// A cell's contents (the caches of `ownership::local_async::targets::Literals`): no identity
/// is shared through one.
impl<T: Codec> Codec for std::cell::RefCell<T> {
    fn enc(&self, w: &mut Writer) {
        self.borrow().enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        std::cell::RefCell::new(T::dec(r))
    }
    fn lists(&self, at: &str, out: &mut Vec<(String, usize)>) {
        self.borrow().lists(at, out);
    }
}

/// As the `Vec` it is.
impl<T: Codec> Codec for velt_syntax::ast::Few<T> {
    fn enc(&self, w: &mut Writer) {
        w.uint(self.len() as u64);
        for v in self {
            v.enc(w);
        }
    }
    fn dec(r: &mut Reader) -> Self {
        Vec::dec(r).into()
    }
    fn lists(&self, at: &str, out: &mut Vec<(String, usize)>) {
        out.push((at.to_string(), self.len()));
    }
}

impl<T: Codec> Codec for Vec<T> {
    fn enc(&self, w: &mut Writer) {
        w.uint(self.len() as u64);
        for v in self {
            v.enc(w);
        }
    }
    fn dec(r: &mut Reader) -> Self {
        r.enter();
        let n = r.len();
        let mut out = Vec::with_capacity(r.capacity::<T>(n));
        for _ in 0..n {
            // A damaged value is dropped whole: no more of its elements are made.
            if r.failed() {
                break;
            }
            out.push(T::dec(r));
        }
        r.leave();
        out
    }
    fn lists(&self, at: &str, out: &mut Vec<(String, usize)>) {
        out.push((at.to_string(), self.len()));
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

impl<A: Codec, B: Codec, C: Codec> Codec for (A, B, C) {
    fn enc(&self, w: &mut Writer) {
        self.0.enc(w);
        self.1.enc(w);
        self.2.enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        let a = A::dec(r);
        let b = B::dec(r);
        (a, b, C::dec(r))
    }
}

/// Maps and sets are stored sorted by key, so that the same unit always encodes to the same
/// bytes (a hash map's order changes from run to run): by the bytes each key encodes to, with its
/// spans' files as their modules' places in the unit (`Writer::for_keys`; keys need no `Ord`:
/// spans have none). `under` is the writer the map is written to.
fn sorted_by_key<'v, K: Codec, V>(
    under: &Writer,
    entries: impl Iterator<Item = (&'v K, V)>,
) -> Vec<(&'v K, V)> {
    let mut entries: Vec<(&K, V)> = entries.collect();
    let mut w = Writer::for_keys(under);
    let mut at = vec![0];
    for (k, _) in &entries {
        k.enc(&mut w);
        at.push(w.out.len());
    }
    let key = |i: usize| &w.out[at[i]..at[i + 1]];
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by(|&i, &j| key(i).cmp(key(j)));
    let mut rank = vec![0; entries.len()];
    for (r, &i) in order.iter().enumerate() {
        rank[i] = r;
    }
    let mut ranked: Vec<(usize, (&K, V))> = rank.into_iter().zip(entries.drain(..)).collect();
    ranked.sort_unstable_by_key(|e| e.0);
    ranked.into_iter().map(|(_, e)| e).collect()
}

impl<K: Codec + std::hash::Hash + Eq, V: Codec> Codec for FxHashMap<K, V> {
    fn enc(&self, w: &mut Writer) {
        let v = sorted_by_key(w, self.iter());
        w.uint(v.len() as u64);
        for (k, val) in v {
            k.enc(w);
            val.enc(w);
        }
    }
    fn dec(r: &mut Reader) -> Self {
        r.enter();
        let n = r.len();
        let cap = r.capacity::<(K, V)>(n);
        let mut out = FxHashMap::with_capacity_and_hasher(cap, Default::default());
        for _ in 0..n {
            if r.failed() {
                break;
            }
            let k = K::dec(r);
            out.insert(k, V::dec(r));
        }
        r.leave();
        out
    }
    fn lists(&self, at: &str, out: &mut Vec<(String, usize)>) {
        out.push((at.to_string(), self.len()));
    }
}

impl<K: Codec + std::hash::Hash + Eq> Codec for FxHashSet<K> {
    fn enc(&self, w: &mut Writer) {
        let v = sorted_by_key(w, self.iter().map(|k| (k, ())));
        w.uint(v.len() as u64);
        for (k, ()) in v {
            k.enc(w);
        }
    }
    fn dec(r: &mut Reader) -> Self {
        r.enter();
        let n = r.len();
        let cap = r.capacity::<K>(n);
        let mut out = FxHashSet::with_capacity_and_hasher(cap, Default::default());
        for _ in 0..n {
            if r.failed() {
                break;
            }
            out.insert(K::dec(r));
        }
        r.leave();
        out
    }
    fn lists(&self, at: &str, out: &mut Vec<(String, usize)>) {
        out.push((at.to_string(), self.len()));
    }
}

impl<K: Codec + Ord, V: Codec> Codec for std::collections::BTreeMap<K, V> {
    fn enc(&self, w: &mut Writer) {
        w.uint(self.len() as u64);
        for (k, v) in self {
            k.enc(w);
            v.enc(w);
        }
    }
    fn dec(r: &mut Reader) -> Self {
        r.enter();
        let n = r.len();
        let mut out = std::collections::BTreeMap::new();
        for _ in 0..n {
            if r.failed() {
                break;
            }
            let k = K::dec(r);
            out.insert(k, V::dec(r));
        }
        r.leave();
        out
    }
    fn lists(&self, at: &str, out: &mut Vec<(String, usize)>) {
        out.push((at.to_string(), self.len()));
    }
}

impl<K: Codec + Ord> Codec for std::collections::BTreeSet<K> {
    fn enc(&self, w: &mut Writer) {
        w.uint(self.len() as u64);
        for k in self {
            k.enc(w);
        }
    }
    fn dec(r: &mut Reader) -> Self {
        r.enter();
        let n = r.len();
        let mut out = std::collections::BTreeSet::new();
        for _ in 0..n {
            if r.failed() {
                break;
            }
            out.insert(K::dec(r));
        }
        r.leave();
        out
    }
    fn lists(&self, at: &str, out: &mut Vec<(String, usize)>) {
        out.push((at.to_string(), self.len()));
    }
}

impl<A: Codec, B: Codec, C: Codec, D: Codec> Codec for (A, B, C, D) {
    fn enc(&self, w: &mut Writer) {
        self.0.enc(w);
        self.1.enc(w);
        self.2.enc(w);
        self.3.enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        let a = A::dec(r);
        let b = B::dec(r);
        let c = C::dec(r);
        (a, b, c, D::dec(r))
    }
}
