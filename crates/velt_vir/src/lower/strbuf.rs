//! Emitting calls to std's string builder (the `strbuf_*` and `str_push_*` hooks,
//! std/lang/string/builder.velt, rt_abi_async.md §12.1),
//! shared by `JSON.stringify`, the format glue behind `console.log`/`${x}` and template literals.
//! A builder has the `VeltStr` layout, so a filled builder local *is* the owned result string.

use velt_sema::hir::{TyId, TyKind};

use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{cint, FnLower};
use crate::atomic::{AtomicCall, Order};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Stmt, Ty, STR_AGG};

/// The longest literal text appended with the inline fast path (longer text is one call).
const INLINE_PUSH_MAX: usize = 32;

/// `StringBuilder.append`, whose literal arguments are appended inline.
const STRING_BUILDER_APPEND: &str = "std/text/string_builder::StringBuilder.append";

/// The class whose text `append` adds to.
const STRING_BUILDER: &str = "std/text/string_builder::StringBuilder";

impl FnLower<'_, '_> {
    /// A fresh empty builder local with room for `cap` bytes (0 = allocate on first push),
    /// and its address.
    pub(super) fn new_strbuf(&mut self, cap: u64) -> (vir::Local, Operand) {
        let buf = self.temp(Ty::Agg(STR_AGG));
        let bp = self.addr(Place::local(buf));
        self.strbuf_new_at(cint(cap as i128, Ty::U64), bp.clone());
        (buf, bp)
    }

    /// [`new_strbuf`](Self::new_strbuf) with a capacity computed at run time (a `u64`).
    pub(super) fn new_strbuf_sized(&mut self, cap: Operand) -> (vir::Local, Operand) {
        let buf = self.temp(Ty::Agg(STR_AGG));
        let bp = self.addr(Place::local(buf));
        self.strbuf_new_at(cap, bp.clone());
        (buf, bp)
    }

    /// std's `strbufNew(cap)` into the builder at `bp`.
    pub(super) fn strbuf_new_at(&mut self, cap: Operand, bp: Operand) {
        hooks::strbuf_new(self, ty::U64::arg(cap)).emit_at(self, bp);
    }

    /// std's `strbufFinish(buf)`: the built string moved to the address `out`, the builder left
    /// empty.
    pub(super) fn strbuf_finish_at(&mut self, buf: Operand, out: Operand) {
        hooks::strbuf_finish(self, ty::Str::arg(buf)).emit_at(self, out);
    }

    /// std's `strPushByte(buf, b)`.
    fn push_byte_call(&mut self, buf: Operand, b: Operand) {
        hooks::str_push_byte(self, ty::Str::arg(buf), ty::U8::arg(b)).emit(self);
    }

    /// std's `strPushText(buf, at, w1)`: `w1` the text's byte count, its units above.
    pub(super) fn push_text_call(&mut self, buf: Operand, at: Operand, w1: Operand) {
        let at = self.rvalue_temp(Ty::U64, Rvalue::Cast(at, Ty::U64));
        hooks::str_push_text(self, ty::Str::arg(buf), ty::U64::arg(at), ty::U64::arg(w1))
            .emit(self);
    }

    /// std's `strPushWords(buf, w0, w1, w2, n)`.
    fn push_words_call(&mut self, buf: Operand, w: [Operand; 3], n: Operand) {
        let [w0, w1, w2] = w.map(ty::U64::arg);
        hooks::str_push_words(self, ty::Str::arg(buf), w0, w1, w2, ty::U64::arg(n)).emit(self);
    }

    /// Append static text to the builder at `buf` (one byte, or a static chunk).
    pub(super) fn push_text(&mut self, buf: &Operand, text: &str) {
        match text.as_bytes() {
            [] => {}
            [b] => self.push_byte_call(buf.clone(), cint(*b as i128, Ty::U8)),
            bytes => {
                let sid = self.cx.static_bytes(bytes.to_vec(), 1);
                let p = Operand::Const(Const::Static(sid), Ty::Ptr);
                // The length argument carries the unit count too (rt_abi_async.md §12.1).
                let w1 = super::strings::str_w1(text);
                self.push_text_call(buf.clone(), p, cint(w1 as i128, Ty::U64));
            }
        }
    }

    /// Append `n` ASCII bytes, which `write` stores at the pointer it is given, to the builder
    /// at `buf`: the builder's fast path (`VeltStr::push_ascii`) inline, `slow_path` (the hook
    /// call) when it fails. The fast path: a plain heap string (not inline, not a slice: bits 62
    /// and 63 of `w2` clear, `w2` its capacity) with room for the bytes; they go after the text
    /// and `w1` gains `n` bytes and `n` units (#1677).
    ///
    /// It does not check that the buffer has no other reference, as `push_ascii` does. For
    /// `JSON.stringify`'s builder there is none: it is fresh (`strbufNew`), and no code
    /// but its glue (and the Velt writers it is handed to, which only append) sees it before
    /// `finish` makes it a string. A `StringBuilder`'s buffer may be shared (`toString()`), and
    /// writing after its text is still safe: every other holder of the buffer is a string whose
    /// length ends at or before the builder's, and appends in place only once it is the only
    /// holder (the append checks the count), when the builder no longer has the buffer. So the
    /// bytes after the builder's text are the builder's.
    fn push_ascii_inline(
        &mut self,
        buf: &Operand,
        n: u64,
        write: impl FnOnce(&mut Self, Operand),
        slow_path: impl FnOnce(&mut Self),
    ) {
        self.push_ascii_fast(buf, n, false, write, slow_path)
    }

    /// Append the literal `text` to the string at `buf` that an assignment appends to
    /// (`s += "…" + x`, append.rs): ASCII of up to [`INLINE_PUSH_MAX`] bytes with the builder's
    /// fast path inline, which here also tests that the buffer has no other holder (its count
    /// is 1, as std's `isOnly` reads it). Unlike a builder's, a string's buffer may be shared
    /// by another string that appends too (`t = s; s += "a"; t += "b"`): both would write past
    /// the same text. Anything else is std's `strPushText`, as [`push_text`](Self::push_text).
    pub(super) fn push_text_onto(&mut self, buf: &Operand, text: &str) {
        if text.len() < 2 || !text.is_ascii() || text.len() > INLINE_PUSH_MAX {
            return self.push_text(buf, text);
        }
        let n = text.len() as u64;
        let sid = self.cx.static_bytes(text.as_bytes().to_vec(), 1);
        let p = Operand::Const(Const::Static(sid), Ty::Ptr);
        let w1 = cint((n * 0x1_0000_0001) as i128, Ty::U64);
        let (b, p2) = (buf.clone(), p.clone());
        self.push_ascii_fast(
            buf,
            n,
            true,
            |lw, dst| {
                lw.push_stmt(Stmt::MemCopy {
                    dst,
                    src: p,
                    size: n,
                })
            },
            |lw| lw.push_text_call(b, p2, w1),
        );
    }

    /// [`push_ascii_inline`](Self::push_ascii_inline), with the fast path also requiring the
    /// buffer's count to be 1 when `only`.
    fn push_ascii_fast(
        &mut self,
        buf: &Operand,
        n: u64,
        only: bool,
        write: impl FnOnce(&mut Self, Operand),
        slow_path: impl FnOnce(&mut Self),
    ) {
        let p = Place {
            local: self.copy_to_temp(buf.clone(), Ty::Ptr),
            proj: [Proj::Deref(Ty::Agg(STR_AGG))].into(),
        };
        let w0 = Operand::Copy(proj(&p, Proj::Field(0)));
        let w1 = self.copy_to_temp(Operand::Copy(proj(&p, Proj::Field(1))), Ty::U64);
        let w2 = self.copy_to_temp(Operand::Copy(proj(&p, Proj::Field(2))), Ty::U64);
        let (w1, w2) = (
            Operand::Copy(Place::local(w1)),
            Operand::Copy(Place::local(w2)),
        );
        let len = self.u64_op(BinOp::BitAnd, w1.clone(), cint(0xffff_ffff, Ty::U64));
        let end = self.u64_op(BinOp::Add, len.clone(), cint(n as i128, Ty::U64));
        // Heap, not a slice (w2 below 2^62 and not 0), and room: `0 < w2`, `w2 < 2^62` and
        // `end <= w2` in two compares, since `end` is at least 1.
        let tag = self.u64_op(BinOp::UShr, w2.clone(), cint(62, Ty::U64));
        let plain = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, cint(0, Ty::U64)));
        let room = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, end.clone(), w2));
        let ok = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, plain, room));
        let (fast, slow, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(ok, fast, slow);
        self.switch_to(fast);
        if only {
            // The buffer's count, 8 bytes before its first byte in either kind of heap buffer
            // (std/lang/string/prefix.velt `COUNT`), read as `isOnly` reads it.
            let at = self.u64_op(BinOp::Sub, w0.clone(), cint(8, Ty::U64));
            let at = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(at, Ty::Ptr));
            let count = self.atomic_call(
                AtomicCall::Load {
                    bits: 64,
                    order: Order::Acquire,
                },
                vec![at],
            );
            let one =
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, count, cint(1, Ty::U64)));
            let unique = self.new_block();
            self.branch(one, unique, slow);
            self.switch_to(unique);
        }
        let data = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(w0, Ty::Ptr));
        let dst = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, data, len));
        write(self, dst);
        let grown = self.u64_op(BinOp::Add, w1, cint((n * 0x1_0000_0001) as i128, Ty::U64));
        self.assign(proj(&p, Proj::Field(1)), Rvalue::Use(grown));
        self.goto(done);
        self.switch_to(slow);
        slow_path(self);
        self.goto(done);
        self.switch_to(done);
    }

    /// Expression `e` (an integer) as a `u64`.
    pub(super) fn expr_as_u64(&mut self, e: &velt_sema::hir::Expr) -> Operand {
        let v = self.expr(e);
        let t = self.sub(e.ty);
        let from = self.cx.ty(t);
        self.cast_to(v, from, Ty::U64)
    }

    /// `strAsciiWords(w0, w1, w2, len)`: the inline ASCII string of `len` (at most 23) bytes
    /// held in the words (bytes past `len` are 0, std's promise): the words, with byte 23 the
    /// inline tag `0x80 | len` (rt_abi.md "Strings"). No call.
    pub(super) fn str_ascii_words(&mut self, w: [Operand; 3], len: Operand, ty: TyId) -> Operand {
        let [w0, w1, w2] = w;
        let out = self.temp(Ty::Agg(STR_AGG));
        let low = self.u64_op(BinOp::BitAnd, w2, cint(0x00ff_ffff_ffff_ffff, Ty::U64));
        let tag = self.u64_op(BinOp::BitOr, len, cint(0x80, Ty::U64));
        let tag = self.u64_op(BinOp::Shl, tag, cint(56, Ty::U64));
        let w2 = self.u64_op(BinOp::BitOr, low, tag);
        for (i, v) in [w0, w1, w2].into_iter().enumerate() {
            self.assign(
                proj(&Place::local(out), Proj::Field(i as u32)),
                Rvalue::Use(v),
            );
        }
        self.own_temp(out, ty);
        Operand::Copy(Place::local(out))
    }

    /// `strBorrowedWords(ptr, w1)`: the static (borrowed) string `{ptr, w1, 0}` (rt_abi.md
    /// "Strings"); std makes it only from a sub-range of a static string. No call.
    pub(super) fn str_borrowed_words(&mut self, ptr: Operand, w1: Operand, ty: TyId) -> Operand {
        self.str_from_words([ptr, w1, cint(0, Ty::U64)], ty)
    }

    /// `strFromWords(w0, w1, w2)`: the owned string value made of the three words (rt_abi.md
    /// "Strings"), in whatever form they are. No call.
    pub(super) fn str_from_words(&mut self, words: [Operand; 3], ty: TyId) -> Operand {
        let out = self.temp(Ty::Agg(STR_AGG));
        for (i, v) in words.into_iter().enumerate() {
            self.assign(
                proj(&Place::local(out), Proj::Field(i as u32)),
                Rvalue::Use(v),
            );
        }
        self.own_temp(out, ty);
        Operand::Copy(Place::local(out))
    }

    /// `strStoreWords(s, w0, w1, w2)`: the three words stored as the string at `p`, in place;
    /// what it held is not dropped (the caller gave its reference back or moved it on). No call.
    pub(super) fn str_store_words(&mut self, p: &Place, words: [Operand; 3]) {
        for (i, v) in words.into_iter().enumerate() {
            self.assign(proj(p, Proj::Field(i as u32)), Rvalue::Use(v));
        }
    }

    /// `strbufPushAsciiWords(buf, w0, w1, w2, len)`: append the first `len` (at most 24) bytes
    /// of the words, ASCII, to the builder at `buf`. Fast path as [`Self::push_ascii_inline`]'s
    /// (which says why the bytes after a builder's text are its own), with room for all 24
    /// bytes: the words are copied there whole and the length grows by `len`. Otherwise an
    /// inline builder that still fits gets the words OR'd in, and any other calls
    /// `strPushWords` with them by value.
    pub(super) fn strbuf_push_ascii_words(&mut self, buf: Operand, w: [Operand; 3], n: Operand) {
        let words = self.temp(Ty::Agg(STR_AGG));
        for (i, v) in w.into_iter().enumerate() {
            self.assign(
                proj(&Place::local(words), Proj::Field(i as u32)),
                Rvalue::Use(v),
            );
        }
        let n = self.copy_to_temp(n, Ty::U64);
        let n = Operand::Copy(Place::local(n));
        let p = Place {
            local: self.copy_to_temp(buf.clone(), Ty::Ptr),
            proj: [Proj::Deref(Ty::Agg(STR_AGG))].into(),
        };
        let w0 = Operand::Copy(proj(&p, Proj::Field(0)));
        let w1 = self.copy_to_temp(Operand::Copy(proj(&p, Proj::Field(1))), Ty::U64);
        let w2 = self.copy_to_temp(Operand::Copy(proj(&p, Proj::Field(2))), Ty::U64);
        let (w1, w2) = (
            Operand::Copy(Place::local(w1)),
            Operand::Copy(Place::local(w2)),
        );
        let len = self.u64_op(BinOp::BitAnd, w1.clone(), cint(0xffff_ffff, Ty::U64));
        let end = self.u64_op(BinOp::Add, len.clone(), cint(24, Ty::U64));
        let tag = self.u64_op(BinOp::UShr, w2.clone(), cint(62, Ty::U64));
        let plain = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, cint(0, Ty::U64)));
        let room = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, end, w2.clone()));
        let ok = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, plain, room));
        let (fast, slow, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(ok, fast, slow);
        self.switch_to(fast);
        let data = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(w0, Ty::Ptr));
        let dst = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, data, len));
        let src = self.addr(Place::local(words));
        self.push_stmt(Stmt::MemCopy { dst, src, size: 24 });
        let both = self.u64_op(BinOp::Mul, n.clone(), cint(0x1_0000_0001, Ty::U64));
        let grown = self.u64_op(BinOp::Add, w1, both);
        self.assign(proj(&p, Proj::Field(1)), Rvalue::Use(grown));
        self.goto(done);
        self.switch_to(slow);
        // An inline ASCII builder (byte 23 is `0x80 | len`) that still fits in 23 bytes: the words
        // go in after its text, in place. Short templates start inline (`user ${i}`).
        let (inline, call) = (self.new_block(), self.new_block());
        let tag = self.u64_op(BinOp::UShr, w2.clone(), cint(56, Ty::U64));
        let kind = self.u64_op(BinOp::BitAnd, tag.clone(), cint(0xe0, Ty::U64));
        let ascii = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, kind, cint(0x80, Ty::U64)),
        );
        let cur = self.u64_op(BinOp::BitAnd, tag, cint(0x1f, Ty::U64));
        let total = self.u64_op(BinOp::Add, cur.clone(), n.clone());
        let fits = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Le, total.clone(), cint(23, Ty::U64)),
        );
        let both = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, ascii, fits));
        self.branch(both, inline, call);
        self.switch_to(inline);
        self.inline_append_words(&p, words, cur, total);
        self.goto(done);
        self.switch_to(call);
        // The words by value: no stack for them, so the call can be the caller's tail call.
        let word = |i: u32| Operand::Copy(proj(&Place::local(words), Proj::Field(i)));
        self.push_words_call(buf, [word(0), word(1), word(2)], n);
        self.goto(done);
        self.switch_to(done);
    }

    /// `strbufPushAsciiWord(buf, w, len)`: append the first `len` (at most 8) bytes of `w`,
    /// ASCII, to the builder at `buf`. An inline ASCII builder of fewer than 16 bytes (byte 23 is
    /// `0x80 | cur`, `cur < 16`: one test of `byte23 & 0xf0`) gets the word stored at byte `cur`
    /// of the builder itself and byte 23 raised by `len`: the store ends by byte 22, and the
    /// word's bytes past `len` are 0, as the builder's bytes past its text are. A plain heap
    /// builder with room for 8 more bytes gets the word stored after its text and its length
    /// grown. Anything else calls `strPushWords`. Short templates start inline
    /// (`` `w${i}` ``, `` `user ${i}` ``), so their path is the first and needs no shifts.
    pub(super) fn strbuf_push_ascii_word(&mut self, buf: Operand, w: Operand, n: Operand) {
        let w = self.copy_to_temp(w, Ty::U64);
        let w = Operand::Copy(Place::local(w));
        let wsrc = |lw: &mut Self| {
            let l = match &w {
                Operand::Copy(pl) => pl.local,
                _ => super::ice("a copied word"),
            };
            lw.addr(Place::local(l))
        };
        let n = self.copy_to_temp(n, Ty::U64);
        let n = Operand::Copy(Place::local(n));
        let base = self.copy_to_temp(buf.clone(), Ty::Ptr);
        let p = Place {
            local: base,
            proj: [Proj::Deref(Ty::Agg(STR_AGG))].into(),
        };
        let field = |i: u32| Operand::Copy(proj(&p, Proj::Field(i)));
        let w2 = self.copy_to_temp(field(2), Ty::U64);
        let w2 = Operand::Copy(Place::local(w2));
        let (inline, other, heap, call, done) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        let tag = self.u64_op(BinOp::UShr, w2.clone(), cint(56, Ty::U64));
        let kind = self.u64_op(BinOp::BitAnd, tag.clone(), cint(0xf0, Ty::U64));
        let short = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, kind, cint(0x80, Ty::U64)),
        );
        self.branch(short, inline, other);
        self.switch_to(inline);
        let cur = self.u64_op(BinOp::BitAnd, tag.clone(), cint(0x1f, Ty::U64));
        let at = Operand::Copy(Place::local(base));
        let dst = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, at.clone(), cur.clone()),
        );
        let src = wsrc(self);
        self.push_stmt(Stmt::MemCopy { dst, src, size: 8 });
        // `0x80 | (cur + len)`: `cur + len` is at most 23, so the sum doesn't reach the kind bits.
        // Where the word ends before word 2, that one is stored whole: the next append, and the
        // copy of the finished string, read it whole, and a CPU makes such a read wait until a
        // narrower store before it has reached the cache.
        let (apart, across) = (self.new_block(), self.new_block());
        let low = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, cur, cint(8, Ty::U64)));
        self.branch(low, apart, across);
        self.switch_to(apart);
        let more = self.u64_op(BinOp::Shl, n.clone(), cint(56, Ty::U64));
        let grown = self.u64_op(BinOp::Add, w2.clone(), more);
        self.assign(proj(&p, Proj::Field(2)), Rvalue::Use(grown));
        self.goto(done);
        self.switch_to(across);
        let t = self.u64_op(BinOp::Add, tag, n.clone());
        let t = self.rvalue_temp(Ty::U8, Rvalue::Cast(t, Ty::U8));
        let top = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, at, cint(23, Ty::U64)),
        );
        self.mem_set(top, t, cint(1, Ty::U64));
        self.goto(done);
        self.switch_to(other);
        let w1 = self.copy_to_temp(field(1), Ty::U64);
        let w1 = Operand::Copy(Place::local(w1));
        let len = self.u64_op(BinOp::BitAnd, w1.clone(), cint(0xffff_ffff, Ty::U64));
        let end = self.u64_op(BinOp::Add, len.clone(), cint(8, Ty::U64));
        let kind = self.u64_op(BinOp::UShr, w2.clone(), cint(62, Ty::U64));
        let plain = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, kind, cint(0, Ty::U64)));
        let room = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, end, w2));
        let ok = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, plain, room));
        self.branch(ok, heap, call);
        self.switch_to(heap);
        let data = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(field(0), Ty::Ptr));
        let dst = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, data, len));
        let src = wsrc(self);
        self.push_stmt(Stmt::MemCopy { dst, src, size: 8 });
        let both = self.u64_op(BinOp::Mul, n.clone(), cint(0x1_0000_0001, Ty::U64));
        let grown = self.u64_op(BinOp::Add, w1, both);
        self.assign(proj(&p, Proj::Field(1)), Rvalue::Use(grown));
        self.goto(done);
        self.switch_to(call);
        let zero = || cint(0, Ty::U64);
        self.push_words_call(buf, [w, zero(), zero()], n);
        self.goto(done);
        self.switch_to(done);
    }

    /// The inline string at `p` (ASCII, `cur` bytes) with the words of `words` after its text,
    /// `total` bytes in all (at most 23): the words shifted `cur % 8` bytes on, OR'd into the
    /// string's words from word `cur / 8` (its bytes past its text are 0), and byte 23 rewritten
    /// as `0x80 | total`. The word offset is a branch: a loop appends at the same place each
    /// time, so it is predicted, and costs less than selecting words by masks.
    fn inline_append_words(&mut self, p: &Place, words: vir::Local, cur: Operand, total: Operand) {
        let word = |i: u32| Operand::Copy(proj(&Place::local(words), Proj::Field(i)));
        let (a0, a1, a2) = (word(0), word(1), word(2));
        let r = self.u64_op(BinOp::BitAnd, cur.clone(), cint(7, Ty::U64));
        let r = self.u64_op(BinOp::Mul, r, cint(8, Ty::U64));
        let q = self.u64_op(BinOp::UShr, cur, cint(3, Ty::U64));
        // `(a >> 1) >> (63 - r)` is `a >> (64 - r)`, and 0 when `r` is 0.
        let back = self.u64_op(BinOp::Sub, cint(63, Ty::U64), r.clone());
        let carry = |lw: &mut Self, a: Operand| {
            let half = lw.u64_op(BinOp::UShr, a, cint(1, Ty::U64));
            lw.u64_op(BinOp::UShr, half, back.clone())
        };
        let s0 = self.u64_op(BinOp::Shl, a0.clone(), r.clone());
        let c0 = carry(self, a0);
        let s1 = self.u64_op(BinOp::Shl, a1.clone(), r.clone());
        let s1 = self.u64_op(BinOp::BitOr, s1, c0);
        let c1 = carry(self, a1);
        let s2 = self.u64_op(BinOp::Shl, a2, r);
        let s2 = self.u64_op(BinOp::BitOr, s2, c1);
        // OR the shifted words in from word `q` (0, 1 or 2).
        let or_into = |lw: &mut Self, i: u32, v: &Operand| {
            let old = Operand::Copy(proj(p, Proj::Field(i)));
            let new = lw.u64_op(BinOp::BitOr, old, v.clone());
            lw.assign(proj(p, Proj::Field(i)), Rvalue::Use(new));
        };
        let (at0, rest, at1, at2, tag) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        let first = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, q.clone(), cint(0, Ty::U64)),
        );
        self.branch(first, at0, rest);
        self.switch_to(at0);
        or_into(self, 0, &s0);
        or_into(self, 1, &s1);
        or_into(self, 2, &s2);
        self.goto(tag);
        self.switch_to(rest);
        let second = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, q, cint(1, Ty::U64)));
        self.branch(second, at1, at2);
        self.switch_to(at1);
        or_into(self, 1, &s0);
        or_into(self, 2, &s1);
        self.goto(tag);
        self.switch_to(at2);
        or_into(self, 2, &s0);
        self.goto(tag);
        self.switch_to(tag);
        let old = Operand::Copy(proj(p, Proj::Field(2)));
        let w2 = self.u64_op(BinOp::BitAnd, old, cint(0x00ff_ffff_ffff_ffff, Ty::U64));
        let tag = self.u64_op(BinOp::BitOr, total, cint(0x80, Ty::U64));
        let tag = self.u64_op(BinOp::Shl, tag, cint(56, Ty::U64));
        let w2 = self.u64_op(BinOp::BitOr, w2, tag);
        self.assign(proj(p, Proj::Field(2)), Rvalue::Use(w2));
    }

    /// Is the place `e` the text of a `StringBuilder`? std's code passes it as a `string` to
    /// functions that append to it, and it is private: whoever is given it gets the builder.
    pub(super) fn builder_text(&mut self, e: &velt_sema::hir::Expr) -> bool {
        let velt_sema::hir::ExprKind::Field { base, index: 0, .. } = &e.kind else {
            return false;
        };
        let TyKind::Adt(d, _) = self.kind(base.ty) else {
            return false;
        };
        matches!(self.cx.hir.def(d), velt_sema::hir::Def::Adt(a) if a.name == STRING_BUILDER)
    }

    /// `b.append("text")` on a `StringBuilder` (string-building.md "Inline appends", #1677):
    /// literal ASCII text appended with the builder's fast path inline, as `JSON.stringify`'s glue
    /// appends its literal text ([`Self::push_ascii_inline`] says why a shared buffer needs no
    /// count check). `None`: not such a call (it is compiled as written).
    pub(super) fn builder_append_literal(
        &mut self,
        name: &str,
        args: &[velt_sema::hir::Expr],
    ) -> Option<Operand> {
        if name != STRING_BUILDER_APPEND {
            return None;
        }
        let [recv, s] = args else {
            return None;
        };
        let velt_sema::hir::ExprKind::Lit(velt_sema::hir::Lit::Str(text)) = &s.kind else {
            return None;
        };
        if text.is_empty() || !text.is_ascii() || text.len() > INLINE_PUSH_MAX {
            return None;
        }
        let recv_ty = self.sub(recv.ty);
        let (argv, _) = self.borrow_args(std::slice::from_ref(recv), None, false, None);
        let obj = self.copy_to_temp(argv.into_iter().next()?, Ty::Ptr);
        let field = self.field_place(&Place::local(obj), recv_ty, 0);
        let buf = self.addr(field);
        let bytes = text.as_bytes();
        let n = bytes.len() as u64;
        let w1 = cint((n * 0x1_0000_0001) as i128, Ty::U64);
        if let [b] = bytes {
            let byte = cint(*b as i128, Ty::U8);
            let b2 = byte.clone();
            let slow_buf = buf.clone();
            self.push_ascii_inline(
                &buf,
                1,
                |lw, dst| {
                    let at = Place {
                        local: lw.copy_to_temp(dst, Ty::Ptr),
                        proj: [Proj::Deref(Ty::U8)].into(),
                    };
                    lw.assign(at, Rvalue::Use(byte));
                },
                |lw| lw.push_byte_call(slow_buf, b2),
            );
        } else {
            let sid = self.cx.static_bytes(bytes.to_vec(), 1);
            let p = Operand::Const(Const::Static(sid), Ty::Ptr);
            let (b3, p3) = (buf.clone(), p.clone());
            self.push_ascii_inline(
                &buf,
                n,
                |lw, dst| {
                    lw.push_stmt(Stmt::MemCopy {
                        dst,
                        src: p,
                        size: n,
                    })
                },
                |lw| lw.push_text_call(b3, p3, w1),
            );
        }
        Some(super::unit())
    }

    /// A call of a builder hook that std code makes (`hookCall("str_push_byte", …)`,
    /// `hookCall("str_append", …)`: the hook compiled in, by its qualified name, or its prebuilt
    /// object's declared entry, by its symbol) and lowering appends itself: a one-byte append ([`Self::strbuf_push_byte_inline`]) or a literal
    /// one ([`Self::strbuf_push_literal`]). `None`: not such a call.
    pub(super) fn std_builder_call(
        &mut self,
        name: &str,
        args: &[velt_sema::hir::Expr],
    ) -> Option<Operand> {
        self.strbuf_push_byte_inline(name, args)
            .or_else(|| self.strbuf_push_literal(name, args))
    }

    /// `strAppend(buf, "text")` in std code (std/lang/hooks/inspect.velt): the literal's bytes
    /// appended as lowering appends its own constant text, without making a string of them first;
    /// `strAppend(buf, t)` of any other piece as lowering's own append of a string. `None`: not
    /// such a call.
    fn strbuf_push_literal(
        &mut self,
        name: &str,
        args: &[velt_sema::hir::Expr],
    ) -> Option<Operand> {
        if name != velt_common::std_hook!(str_append) && name != "velt_hook_str_append" {
            return None;
        }
        let [buf, s] = args else {
            return None;
        };
        use velt_sema::hir::PassMode;
        let velt_sema::hir::ExprKind::Lit(velt_sema::hir::Lit::Str(text)) = &s.kind else {
            // Any other piece: the hook's call, both strings by their address as lowering's own
            // appends pass them (`push_str`), not the copy a call of a Velt function may make
            // of a borrowed argument while it changes the builder.
            let argv = self.lower_args(
                args,
                &[PassMode::Borrow, PassMode::Borrow],
                super::call::Stabilize::No,
                None,
                0,
            );
            let [b, t] = <[Operand; 2]>::try_from(argv).ok()?;
            if !self.dead() {
                self.push_str(&b, t);
            }
            return Some(super::unit());
        };
        let text = text.clone();
        let argv = self.lower_args(
            std::slice::from_ref(buf),
            &[PassMode::Borrow],
            super::call::Stabilize::No,
            None,
            0,
        );
        let b = argv.into_iter().next()?;
        self.push_text(&b, &text);
        Some(super::unit())
    }

    /// `strPushByte(buf, b)` in std code with a constant ASCII byte (the JSON writer's
    /// quotes, signs and points): the byte stored after the text of a plain heap builder with
    /// room, and its length raised by one byte and one unit, without a call
    /// ([`Self::push_ascii_inline`] says why the bytes after a builder's text are its own); any
    /// other builder, and any other byte, calls `strPushByte`. `None`: not such a call.
    fn strbuf_push_byte_inline(
        &mut self,
        name: &str,
        args: &[velt_sema::hir::Expr],
    ) -> Option<Operand> {
        let byte_hook =
            name == velt_common::std_hook!(str_push_byte) || name == "velt_hook_str_push_byte";
        if !byte_hook || args.len() != 2 {
            return None;
        }
        use velt_sema::hir::PassMode;
        let argv = self.lower_args(
            args,
            &[PassMode::Borrow, PassMode::Copy],
            super::call::Stabilize::No,
            None,
            0,
        );
        let [b, byte] = <[Operand; 2]>::try_from(argv).ok()?;
        if self.dead() {
            return Some(super::unit());
        }
        let call =
            |lw: &mut Self, b: &Operand, byte: &Operand| lw.push_byte_call(b.clone(), byte.clone());
        // Only a constant ASCII byte (the writers' punctuation): a byte known only at run time is
        // cold code (the start-up CPU check's names, the inspect hooks' digits), which the call
        // keeps small.
        if !matches!(byte, Operand::Const(Const::Int(v), _) if (0..0x80).contains(&v.get())) {
            call(self, &b, &byte);
            return Some(super::unit());
        }
        let (b2, byte2, byte3) = (b.clone(), byte.clone(), byte.clone());
        self.push_ascii_inline(
            &b,
            1,
            |lw, dst| {
                let at = Place {
                    local: lw.copy_to_temp(dst, Ty::Ptr),
                    proj: [Proj::Deref(Ty::U8)].into(),
                };
                lw.assign(at, Rvalue::Use(byte2));
            },
            |lw| call(lw, &b2, &byte3),
        );
        Some(super::unit())
    }

    /// Append the string at address `s` to the builder at `buf`.
    pub(super) fn push_str(&mut self, buf: &Operand, s: Operand) {
        hooks::str_append(self, ty::Str::arg(buf.clone()), ty::Str::arg(s)).emit(self);
    }

    /// Append `Symbol(<description>)` for the symbol `s`, as `String(s)` and `console.log` write
    /// it: a symbol is the address of its record, whose first 24 bytes are its description
    /// (rt_abi.md "Symbols"; `""` without one).
    pub(super) fn push_symbol(&mut self, buf: &Operand, s: Operand) {
        self.push_text(buf, "Symbol(");
        self.push_str(buf, s);
        self.push_text(buf, ")");
    }

    /// Append the float `v` of type `ty` the way `console.log` prints it (`-0` is `-0`).
    pub(super) fn push_inspect_float(&mut self, buf: &Operand, v: Operand, ty: TyId) {
        let v = self.float_as_f64(v, ty);
        let (b, v) = (ty::Str::arg(buf.clone()), ty::F64::arg(v));
        _ = hooks::number_inspect_push(self, Construct::TextFloat, b, v).emit(self);
    }

    /// Append an int/float/bool (or C-like enum discriminant) `v` of type `ty` in JS format, for
    /// formatting glue (`Construct::Format`).
    pub(super) fn push_scalar(&mut self, buf: &Operand, v: Operand, ty: TyId) {
        self.push_scalar_for(buf, v, ty, hooks::Construct::Format);
    }

    /// [`Self::push_scalar`] for construct `c`, which sema demanded the integer hooks for.
    pub(super) fn push_scalar_for(&mut self, buf: &Operand, v: Operand, ty: TyId, c: Construct) {
        let from = self.cx.ty(ty);
        let b = buf.clone();
        match self.cx.kind(ty) {
            // std's number printing (velt_common `std_hooks.rs`): its float printing inline where
            // the program loaded it (checked on demand), else `number_push`.
            TyKind::Float(_) => {
                let v = self.float_as_f64(v, ty);
                let args = || (ty::Str::arg(b.clone()), ty::F64::arg(v.clone()));
                let (b1, v1) = args();
                match hooks::float_push(self, b1, v1) {
                    Some(call) => _ = call.emit(self),
                    None => {
                        let (b2, v2) = args();
                        let f = Construct::TextFloat;
                        _ = hooks::number_push(self, f, b2, v2).emit(self);
                    }
                }
            }
            // One of two literals: no call to format a boolean.
            TyKind::Bool => {
                let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
                self.branch(v, yes, no);
                self.switch_to(yes);
                self.push_text(&b, "true");
                self.goto(done);
                self.switch_to(no);
                self.push_text(&b, "false");
                self.goto(done);
                self.switch_to(done);
            }
            // std's integer printing, which every program has (#2197).
            TyKind::Int(it) if !it.is_signed() => {
                let v = self.cast_to(v, from, Ty::U64);
                _ = hooks::uint_push(self, c, ty::Str::arg(b), ty::U64::arg(v)).emit(self);
            }
            // An integer, or a C-like enum's discriminant.
            _ => {
                let v = self.cast_to(v, from, Ty::I64);
                _ = hooks::int_push(self, c, ty::Str::arg(b), ty::I64::arg(v)).emit(self);
            }
        }
    }
}
