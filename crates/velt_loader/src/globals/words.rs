//! Which identifiers a module's source may have ([`Words`]).

use super::{ident_byte, mentions};

/// A module's source, asked whether it [`mentions`] each of the globals' many names. One walk
/// over it marks the hash of each of its identifiers ([`Marks`]): a name whose mark is missing is
/// not there, which is the answer for nearly all; the few others are searched for.
pub(crate) struct Words<'s> {
    pub(crate) src: &'s str,
    pub(super) marks: std::rc::Rc<Marks>,
    /// What the module's code has, looked for once ([`super::Holds`]). Kept with the marks.
    pub(super) code: std::rc::Rc<std::cell::OnceCell<super::Holds>>,
}

/// One bit per hash of the identifiers of a source.
pub(crate) struct Marks([u64; Marks::WORDS]);

impl Marks {
    /// 16,384 bits: a file has some hundred different identifiers, so one name in fifty that it
    /// lacks is searched for in vain.
    const WORDS: usize = 256;

    /// The hash of an identifier's bytes, one step (FNV-1a); [`Self::at`] takes its high bits.
    fn step(hash: u32, byte: u8) -> u32 {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    }
    const START: u32 = 0x811c_9dc5;

    /// The word and the bit of `hash`.
    fn at(hash: u32) -> (usize, u64) {
        let bit = (hash >> 18) as usize;
        (bit / 64, 1 << (bit % 64))
    }

    pub(super) fn of(src: &str) -> Marks {
        // By bytes: identifier characters are ASCII, and every byte of a longer UTF-8 character
        // is 0x80 or above, so a run of identifier bytes starts and ends on character boundaries.
        let mut marks = Marks([0; Marks::WORDS]);
        let mut hash = Marks::START;
        let mut within = false;
        for &b in src.as_bytes() {
            if ident_byte(b) {
                hash = Marks::step(hash, b);
                within = true;
            } else if within {
                marks.set(hash);
                hash = Marks::START;
                within = false;
            }
        }
        if within {
            marks.set(hash);
        }
        marks
    }

    fn set(&mut self, hash: u32) {
        let (word, bit) = Marks::at(hash);
        self.0[word] |= bit;
    }

    fn may_have(&self, name: &str) -> bool {
        let (word, bit) = Marks::at(name.bytes().fold(Marks::START, Marks::step));
        self.0[word] & bit != 0
    }
}

impl<'s> Words<'s> {
    /// What the code of `module`, whose source this is, has.
    pub(super) fn holds(&self, module: &velt_syntax::ast::Module) -> super::Holds {
        *self.code.get_or_init(|| super::Holds::of(module))
    }

    pub(crate) fn of(src: &'s str) -> Words<'s> {
        let marks = std::rc::Rc::new(Marks::of(src));
        Words {
            src,
            marks,
            code: Default::default(),
        }
    }

    /// [`mentions`], for a name of identifier characters searched for only when its mark is there.
    pub(crate) fn has(&self, name: &str) -> bool {
        let word = !name.is_empty() && name.bytes().all(ident_byte);
        (!word || self.marks.may_have(name)) && mentions(self.src, name)
    }
}
