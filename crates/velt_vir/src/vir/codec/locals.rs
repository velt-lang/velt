//! A function's local, as its fields one after the other.

use super::*;

impl Codec for LocalDecl {
    fn enc(&self, w: &mut Writer) {
        self.ty.enc(w);
        match self.name() {
            None => w.out.push(0),
            Some(name) => {
                w.out.push(1);
                enc_text(name, w);
            }
        }
        match self.debug() {
            None => w.out.push(0),
            Some(debug) => {
                w.out.push(1);
                debug.enc(w);
            }
        }
        self.lent.enc(w);
        self.counts_live.enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        let ty = Codec::dec(r);
        let mut local = LocalDecl::new(ty, Codec::dec(r));
        local.set_debug(Codec::dec(r));
        local.lent = Codec::dec(r);
        local.counts_live = Codec::dec(r);
        local
    }
}
