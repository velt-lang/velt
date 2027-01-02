//! The path of a place ([`super::Place::proj`]).

use std::mem::ManuallyDrop;
use std::num::NonZeroU32;
use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;

use super::Proj;

/// The steps from a local to the part of it, or of what it points to, that a place names: read as the
/// slice of them. Of ten places nine have none, and of the others most have one: those lie in the path
/// itself. Two and more are in a block of their own, of the size they need.
pub struct ProjPath {
    /// One more than the number of steps, so that an `Option` of a path needs no room of its own.
    count: NonZeroU32,
    steps: Steps,
}

/// Which field it is, [`ProjPath::len`] says: `none` of 0, `one` of 1, `more` of any other.
#[repr(C)]
union Steps {
    none: (),
    one: ManuallyDrop<Proj>,
    more: More,
}

/// The first of a boxed slice's steps, on the 4 bytes a [`Proj`] lies on: a place, whose local is one
/// of those, is 16 bytes so.
#[derive(Clone, Copy)]
#[repr(C, packed(4))]
struct More(NonNull<Proj>);

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<ProjPath>() == 12 && size_of::<super::Place>() == 16);
const _: () = assert!(size_of::<Option<ProjPath>>() == size_of::<ProjPath>());

const _: () = {
    const fn both<T: Send + Sync>() {}
    both::<Proj>()
};
// SAFETY: a path owns its steps, as a boxed slice does, and gives them out only by a borrow of itself;
// they may go to other threads and be read by them (above).
unsafe impl Send for ProjPath {}
// SAFETY: as above.
unsafe impl Sync for ProjPath {}

impl ProjPath {
    pub const fn new() -> ProjPath {
        ProjPath {
            count: NonZeroU32::MIN,
            steps: Steps { none: () },
        }
    }

    pub const fn one(step: Proj) -> ProjPath {
        ProjPath {
            count: NonZeroU32::MIN.saturating_add(1),
            steps: Steps {
                one: ManuallyDrop::new(step),
            },
        }
    }

    pub const fn len(&self) -> usize {
        self.count.get() as usize - 1
    }

    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn as_slice(&self) -> &[Proj] {
        self
    }

    /// The path of the steps `which`.
    pub fn part(&self, which: impl std::slice::SliceIndex<[Proj], Output = [Proj]>) -> ProjPath {
        ProjPath::from(&self[which])
    }

    pub fn into_vec(self) -> Vec<Proj> {
        let path = ManuallyDrop::new(self);
        match path.len() {
            0 => vec![],
            // SAFETY: a path of one step holds it, and isn't used or dropped after this.
            1 => vec![ManuallyDrop::into_inner(unsafe {
                std::ptr::read(&path.steps.one)
            })],
            // SAFETY: as above, of a path of more.
            n => unsafe { boxed(path.steps.more, n) }.into_vec(),
        }
    }

    /// Changes the steps as a list.
    pub fn edit<R>(&mut self, change: impl FnOnce(&mut Vec<Proj>) -> R) -> R {
        let mut steps = std::mem::take(self).into_vec();
        let out = change(&mut steps);
        *self = steps.into();
        out
    }

    pub fn push(&mut self, step: Proj) {
        match self.is_empty() {
            true => *self = ProjPath::one(step),
            false => self.edit(|steps| {
                steps.reserve_exact(1);
                steps.push(step);
            }),
        }
    }

    pub fn pop(&mut self) -> Option<Proj> {
        self.edit(Vec::pop)
    }

    /// Takes the steps from `at` on away, as [`Vec::split_off`].
    pub fn split_off(&mut self, at: usize) -> ProjPath {
        self.edit(|steps| steps.split_off(at)).into()
    }
}

/// The block of a path of `len` steps, more than one.
///
/// # Safety
/// `more` is of a path of that many, which doesn't use it again.
unsafe fn boxed(more: More, len: usize) -> Box<[Proj]> {
    let first = { more.0 }.as_ptr();
    // SAFETY: `From<Vec<Proj>>` made it of a boxed slice of `len` steps.
    unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(first, len)) }
}

impl Drop for ProjPath {
    fn drop(&mut self) {
        // (A step holds nothing that is to be freed.)
        const { assert!(!std::mem::needs_drop::<Proj>()) };
        if self.len() > 1 {
            // SAFETY: a path of more than one holds a block, and this is its end.
            drop(unsafe { boxed(self.steps.more, self.len()) });
        }
    }
}

impl Deref for ProjPath {
    type Target = [Proj];

    #[inline]
    fn deref(&self) -> &[Proj] {
        match self.len() {
            0 => &[],
            // SAFETY: a path of one step holds it.
            1 => std::slice::from_ref(unsafe { &self.steps.one }),
            // SAFETY: one of more holds a block of that many, which is borrowed as long as the path.
            n => unsafe { std::slice::from_raw_parts({ self.steps.more.0 }.as_ptr(), n) },
        }
    }
}

impl DerefMut for ProjPath {
    fn deref_mut(&mut self) -> &mut [Proj] {
        match self.len() {
            0 => &mut [],
            // SAFETY: a path of one step holds it.
            1 => std::slice::from_mut(unsafe { &mut self.steps.one }),
            // SAFETY: one of more holds a block of that many, which nothing else borrows.
            n => unsafe { std::slice::from_raw_parts_mut({ self.steps.more.0 }.as_ptr(), n) },
        }
    }
}

impl From<Vec<Proj>> for ProjPath {
    fn from(mut steps: Vec<Proj>) -> ProjPath {
        if steps.len() < 2 {
            return steps.pop().map_or(ProjPath::new(), ProjPath::one);
        }
        let count = u32::try_from(steps.len() + 1)
            .ok()
            .and_then(NonZeroU32::new);
        let first: *mut Proj = Box::into_raw(steps.into_boxed_slice()).cast();
        ProjPath {
            count: count.expect("ICE: a path of four billion steps"),
            steps: Steps {
                // SAFETY: a box's address isn't null.
                more: More(unsafe { NonNull::new_unchecked(first) }),
            },
        }
    }
}

impl From<&[Proj]> for ProjPath {
    fn from(steps: &[Proj]) -> ProjPath {
        match steps {
            [] => ProjPath::new(),
            [step] => ProjPath::one(step.clone()),
            steps => steps.to_vec().into(),
        }
    }
}

impl<const N: usize> From<[Proj; N]> for ProjPath {
    fn from(steps: [Proj; N]) -> ProjPath {
        steps.as_slice().into()
    }
}

impl FromIterator<Proj> for ProjPath {
    fn from_iter<I: IntoIterator<Item = Proj>>(steps: I) -> ProjPath {
        let mut steps = steps.into_iter();
        let Some(first) = steps.next() else {
            return ProjPath::new();
        };
        match steps.next() {
            None => ProjPath::one(first),
            Some(second) => {
                let all: Vec<Proj> = [first, second].into_iter().chain(steps).collect();
                all.into()
            }
        }
    }
}

impl Extend<Proj> for ProjPath {
    fn extend<I: IntoIterator<Item = Proj>>(&mut self, more: I) {
        match self.is_empty() {
            true => *self = more.into_iter().collect(),
            false => self.edit(|steps| steps.extend(more)),
        }
    }
}

impl<'a> IntoIterator for &'a ProjPath {
    type Item = &'a Proj;
    type IntoIter = std::slice::Iter<'a, Proj>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl Clone for ProjPath {
    fn clone(&self) -> ProjPath {
        ProjPath::from(&self[..])
    }
}

impl Default for ProjPath {
    fn default() -> ProjPath {
        ProjPath::new()
    }
}

/// As the list it is.
impl std::fmt::Debug for ProjPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self[..].fmt(f)
    }
}

impl PartialEq for ProjPath {
    fn eq(&self, other: &ProjPath) -> bool {
        self[..] == other[..]
    }
}

impl PartialEq<[Proj]> for ProjPath {
    fn eq(&self, other: &[Proj]) -> bool {
        self[..] == *other
    }
}

impl<const N: usize> PartialEq<[Proj; N]> for ProjPath {
    fn eq(&self, other: &[Proj; N]) -> bool {
        self[..] == other[..]
    }
}

impl PartialEq<Vec<Proj>> for ProjPath {
    fn eq(&self, other: &Vec<Proj>) -> bool {
        self[..] == other[..]
    }
}

impl PartialEq<ProjPath> for Vec<Proj> {
    fn eq(&self, other: &ProjPath) -> bool {
        self[..] == other[..]
    }
}

#[cfg(test)]
mod tests;
