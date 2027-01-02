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
pub(crate) struct Marks {
    bits: Box<[u64]>,
    shift: u32,
}

impl Marks {
    /// A few hundred identifiers fit in 2 KiB. A generated file with thousands of distinct
    /// names would set most of those bits and force a search of the whole file for nearly
    /// every global. Give it about one bit per byte, up to 128 KiB per module.
    fn empty(bytes: usize) -> Self {
        let words = (bytes / 64).clamp(256, 16_384).next_power_of_two();
        Marks {
            bits: vec![0; words].into_boxed_slice(),
            shift: u32::BITS - (words * 64).ilog2(),
        }
    }

    /// The hash of an identifier's bytes, one step (FNV-1a); [`Self::at`] takes its high bits.
    fn step(hash: u32, byte: u8) -> u32 {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    }
    const START: u32 = 0x811c_9dc5;

    /// The word and the bit of `hash`.
    fn at(&self, hash: u32) -> (usize, u64) {
        let bit = (hash >> self.shift) as usize;
        (bit / 64, 1 << (bit % 64))
    }

    pub(super) fn of(src: &str) -> Marks {
        // By bytes: identifier characters are ASCII, and every byte of a longer UTF-8 character
        // is 0x80 or above, so a run of identifier bytes starts and ends on character boundaries.
        let mut marks = Marks::empty(src.len());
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
        let (word, bit) = self.at(hash);
        self.bits[word] |= bit;
    }

    fn may_have(&self, name: &str) -> bool {
        let (word, bit) = self.at(name.bytes().fold(Marks::START, Marks::step));
        self.bits[word] & bit != 0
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

#[test]
fn many_functions_do_not_make_every_missing_global_scan_the_file() {
    use std::fmt::Write;

    for n in [4000, 8000, 16000] {
        let mut src = String::new();
        for i in 0..n {
            writeln!(src, "function f{i}() {{ return {i}; }}").unwrap();
        }
        src.push_str("fetch");
        let words = Words::of(&src);
        assert!(words.has("fetch"));
        assert!(!words.has("etch"));
        for i in 0..n {
            assert!(words.marks.may_have(&format!("f{i}")));
        }
        let searched = (0..1000)
            .filter(|i| words.marks.may_have(&format!("Global{i}")))
            .count();
        assert!(searched < 150, "{n} functions: {searched} searches");
    }
}
