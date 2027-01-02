//! A body that is put away, copied as it lies ([`encode_packed`](super::encode_packed)), and what was
//! noted of it.

use super::*;

/// `f`'s locals and body, put away or not, for [`dec_apart`].
pub(super) fn enc_apart(f: &Function, w: &mut Writer) {
    let mut own = vec![];
    match f.blocks.is_empty() {
        true => f.locals.enc(w),
        false => {
            f.param_locals().enc(w);
            encode_body(f, &mut own);
        }
    }
    w.int(f.block_count() as u64);
    let bytes = match f.is_packed() {
        true => f.packed.bytes(),
        false => own.as_slice(),
    };
    w.int(bytes.len() as u64);
    w.out.extend(bytes);
    f.packed.calls().cloned().enc(w);
}

/// The locals and the body [`enc_apart`] wrote. The body goes to the others ([`Reader::bodies`]).
pub(super) fn dec_apart(r: &mut Reader) -> (Vec<LocalDecl>, Packed) {
    let locals = Codec::dec(r);
    let blocks = r.int() as u32;
    let n = r.length();
    let at = r.bodies.len();
    let body = r.take(n);
    r.bodies.extend_from_slice(body);
    // (One that is declared has none, which lies nowhere.)
    let at = match body.is_empty() {
        true => 0..0,
        false => at..at + body.len(),
    };
    let packed = Packed::read(at, blocks, Codec::dec(r));
    (locals, packed)
}

impl Codec for CallNotes {
    fn enc(&self, w: &mut Writer) {
        self.taken.to_vec().enc(w);
        w.int(self.calls.len() as u64);
        for (id, args) in &self.calls {
            id.enc(w);
            args.to_vec().enc(w);
        }
    }
    fn dec(r: &mut Reader) -> Self {
        let taken = Vec::<FuncId>::dec(r).into();
        let calls = (0..r.length()).map(|_| (Codec::dec(r), Vec::dec(r).into()));
        CallNotes {
            calls: calls.collect(),
            taken,
        }
    }
}
