//! What a function's body says, read as it is written down ([`encode_body`](super::encode_body)) and never
//! made of lists again: for a key of it ([`Seen`]). One that isn't put away is seen the same. A number that means something in one program alone is
//! taken out of the text and told apart.
//!
//! Each type goes by its bytes ([`Codec::see`], which the macros write beside `enc` and `dec`).

use std::marker::PhantomData;

use super::*;

/// A function's signature, locals, code and places.
#[derive(Default)]
pub struct Seen<'b> {
    /// The types of its signature and locals and its blocks as they are written, an aggregate by what it is
    /// (`agg` of [`Function::see`]), and nothing where a function, an extern or a static is named.
    pub code: Vec<u8>,
    /// What the code names there, in its order.
    pub named: Vec<Const>,
    pub locals: Vec<SeenLocal<'b>>,
    /// How many places each block has ([`Function::locs`]).
    pub counts: Vec<u32>,
    /// All of them one after the other, over the ends of blocks: how many in a row are the same.
    pub runs: Vec<(u32, Option<SrcLoc>)>,
}

/// A [`LocalDecl`] without its type.
pub struct SeenLocal<'b> {
    pub name: Option<&'b str>,
    pub debug: Option<LocalDebug>,
    pub lent: bool,
    pub counts_live: bool,
}

impl Function {
    /// What the function says, its body put away or not: of one that isn't, `own` is where the types and the
    /// code are written down for this.
    pub fn see<'b>(&'b self, own: &'b mut Vec<u8>, agg: &dyn Fn(AggId) -> u128) -> Seen<'b> {
        let mut w = Writer {
            out: std::mem::take(own),
            last: None,
            packs: false,
        };
        self.params.enc(&mut w);
        self.ret.enc(&mut w);
        if !self.is_packed() {
            w.int(self.locals.len() as u64);
            self.locals.iter().for_each(|l| l.ty.enc(&mut w));
            self.blocks.enc(&mut w);
        }
        *own = w.out;
        let mut seen = Seen::default();
        seen.code.reserve(own.len() + self.packed.bytes().len());
        let mut e = Eye::new(own, &mut seen.code, &mut seen.named, agg);
        Vec::<Ty>::see(&mut e);
        Ty::see(&mut e);
        if !self.is_packed() {
            Vec::<Ty>::see(&mut e);
            Vec::<BasicBlock>::see(&mut e);
            e.keep();
            self.whole_read(&e.r);
            seen.locals = self.locals.iter().map(SeenLocal::of).collect();
            seen.places_of(&self.locs);
            return seen;
        }
        e.keep();

        let mut e = Eye::new(self.packed.bytes(), &mut seen.code, &mut seen.named, agg);
        let locals = e.r.length();
        e.keep();
        seen.locals = (0..locals).map(|_| local(&mut e)).collect();
        e.from = e.r.bytes;
        Vec::<BasicBlock>::see(&mut e);
        e.keep();
        let mut r = e.r;
        places(&mut r, &mut seen);
        self.whole_read(&r);
        seen
    }

    fn whole_read(&self, r: &Reader) {
        assert!(
            !r.failed && r.bytes.is_empty(),
            "ICE: `{}` is written in a way that can't be read",
            self.symbol
        );
    }
}

impl<'b> SeenLocal<'b> {
    fn of(l: &'b LocalDecl) -> SeenLocal<'b> {
        SeenLocal {
            name: l.name(),
            debug: l.debug().cloned(),
            lent: l.lent,
            counts_live: l.counts_live,
        }
    }
}

impl Seen<'_> {
    /// [`places`] of a function that has them.
    fn places_of(&mut self, locs: &[Vec<Option<SrcLoc>>]) {
        for block in locs {
            self.counts.push(block.len() as u32);
            for &at in block {
                match self.runs.last_mut() {
                    Some((n, last)) if *last == at => *n += 1,
                    _ => self.runs.push((1, at)),
                }
            }
        }
    }
}

fn local<'b>(e: &mut Eye<'b, '_>) -> SeenLocal<'b> {
    e.from = e.r.bytes;
    Ty::see(e);
    e.keep();
    let r = &mut e.r;
    let name = bool::dec(r).then(|| {
        let n = r.length();
        std::str::from_utf8(r.take(n)).unwrap_or_else(|_| {
            r.fail();
            ""
        })
    });
    SeenLocal {
        name,
        debug: Codec::dec(r),
        lent: Codec::dec(r),
        counts_live: Codec::dec(r),
    }
}

/// What [`enc_locs`] wrote, as the runs it is.
fn places(r: &mut Reader, seen: &mut Seen) {
    let mut left = 0;
    for _ in 0..r.length() {
        let n = u32::dec(r);
        seen.counts.push(n);
        let mut of_block = n;
        while of_block > 0 && !r.failed {
            if left == 0 {
                left = u32::dec(r);
                seen.runs.push((left, Codec::dec(r)));
                if left == 0 {
                    return r.fail();
                }
            }
            let here = left.min(of_block);
            (left, of_block) = (left - here, of_block - here);
        }
    }
}

/// Goes over what is written and copies it, but for what stands for something else.
pub(super) struct Eye<'b, 's> {
    pub r: Reader<'b>,
    /// What isn't copied yet, and all after it.
    from: &'b [u8],
    code: &'s mut Vec<u8>,
    named: &'s mut Vec<Const>,
    agg: &'s dyn Fn(AggId) -> u128,
}

impl<'b, 's> Eye<'b, 's> {
    fn new(
        bytes: &'b [u8],
        code: &'s mut Vec<u8>,
        named: &'s mut Vec<Const>,
        agg: &'s dyn Fn(AggId) -> u128,
    ) -> Eye<'b, 's> {
        Eye {
            r: Reader::new(bytes),
            from: bytes,
            code,
            named,
            agg,
        }
    }

    /// Copies what it went over since the last time.
    fn keep(&mut self) {
        let n = self.from.len() - self.r.bytes.len();
        self.code.extend_from_slice(&self.from[..n]);
        self.from = self.r.bytes;
    }

    /// The number here, which is not copied.
    fn number(&mut self) -> u32 {
        self.keep();
        let n = u32::dec(&mut self.r);
        self.from = self.r.bytes;
        n
    }

    pub fn aggregate(&mut self) {
        let id = AggId(self.number());
        if !self.r.failed {
            self.code.extend((self.agg)(id).to_le_bytes());
        }
    }

    pub fn names(&mut self, what: impl Fn(u32) -> Const) {
        let id = self.number();
        self.named.push(what(id));
    }
}

/// Stands for a value of a variant's or a struct's field, for its type.
pub(super) struct Field<T>(PhantomData<T>);

impl<T: Codec> Field<T> {
    pub fn new() -> Field<T> {
        Field(PhantomData)
    }

    pub fn see(&self, e: &mut Eye) {
        T::see(e);
    }

    /// Never called: what it is given to says what `T` is.
    pub fn value(&self) -> T {
        unreachable!("ICE: the value of a field that is only gone over")
    }
}
