//! Values whose fields are mostly empty, thousands of them in std's unit (`units::code`): each is
//! written as a word saying which fields hold something, then those alone.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{Codec, Reader, Writer};

/// Is the value the one `Default` gives?
pub(crate) trait Empty: Default {
    fn empty(&self) -> bool;
}

impl<T> Empty for Vec<T> {
    fn empty(&self) -> bool {
        self.is_empty()
    }
}

impl<K, V> Empty for FxHashMap<K, V> {
    fn empty(&self) -> bool {
        self.is_empty()
    }
}

impl<K> Empty for FxHashSet<K> {
    fn empty(&self) -> bool {
        self.is_empty()
    }
}

impl<T> Empty for Option<T> {
    fn empty(&self) -> bool {
        self.is_none()
    }
}

impl Empty for String {
    fn empty(&self) -> bool {
        self.is_empty()
    }
}

impl Empty for bool {
    fn empty(&self) -> bool {
        !self
    }
}

impl Empty for [bool; 2] {
    fn empty(&self) -> bool {
        *self == [false; 2]
    }
}

impl Empty for u32 {
    fn empty(&self) -> bool {
        *self == 0
    }
}

impl Empty for u64 {
    fn empty(&self) -> bool {
        *self == 0
    }
}

impl Empty for usize {
    fn empty(&self) -> bool {
        *self == 0
    }
}

impl Writer {
    /// The word of a value: a bit per field, the first field's lowest.
    pub(crate) fn full_fields(&mut self, full: &[bool]) {
        let word = (full.iter().enumerate()).fold(0, |w, (i, &f)| w | u64::from(f) << i);
        self.uint(word);
    }
}

impl Reader<'_> {
    pub(crate) fn fields_word(&mut self) -> u64 {
        self.uint()
    }

    /// The next field of a value with what is left of its `word`.
    #[inline(always)]
    pub(crate) fn sparse_field<T: Codec + Default>(&mut self, word: &mut u64) -> T {
        let full = *word & 1 != 0;
        *word >>= 1;
        match full {
            true => T::dec(self),
            false => T::default(),
        }
    }
}

/// `Codec` for structs as `structs!`, the empty fields left out: `Name { a, b }`, at most 64
/// fields.
#[allow(unused_macros)]
macro_rules! sparse {
    ($($ty:ident { $($f:ident),* $(,)? })*) => {$(
        impl $crate::units::codec::Codec for $ty {
            fn enc(&self, w: &mut $crate::units::codec::Writer) {
                const _: () = assert!([$(stringify!($f)),*].len() <= 64);
                let $ty { $($f),* } = self;
                w.full_fields(&[$(!$crate::units::codec::sparse::Empty::empty($f)),*]);
                $(if !$crate::units::codec::sparse::Empty::empty($f) {
                    $crate::units::codec::Codec::enc($f, w);
                })*
            }
            fn dec(r: &mut $crate::units::codec::Reader) -> Self {
                let mut word = r.fields_word();
                // Struct expression fields are evaluated in the order written.
                $ty { $($f: r.sparse_field(&mut word)),* }
            }
        }
        impl $crate::units::codec::sparse::Empty for $ty {
            fn empty(&self) -> bool {
                let $ty { $($f),* } = self;
                true $(&& $crate::units::codec::sparse::Empty::empty($f))*
            }
        }
    )*};
}
pub(crate) use sparse;
