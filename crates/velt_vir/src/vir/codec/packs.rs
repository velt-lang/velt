//! A body that is put away, copied as it lies ([`encode_packed`](super::encode_packed)), and what was
//! noted of it.

use super::*;

impl Codec for Packed {
    fn enc(&self, w: &mut Writer) {
        w.int(self.blocks() as u64);
        w.int(self.bytes().len() as u64);
        w.out.extend(self.bytes());
        self.calls().cloned().enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        let blocks = r.int() as usize;
        let n = r.length();
        let body = r.take(n);
        Packed::of(body, blocks).noting(Codec::dec(r))
    }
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
