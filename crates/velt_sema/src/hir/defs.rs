//! The definitions of a program ([`Defs`]).

use super::{Def, DefId};

/// The definitions of a program, by `DefId`: a list used as a `Vec<Def>` is. By units most of std's
/// are absent ([`Def::Absent`]), 18,000 of 22,000 for a small program; those take a word each here
/// and not a definition's room, which was 6 MB to write and to read (#7066).
#[derive(Clone, Debug, Default)]
pub struct Defs {
    /// The definitions there are, in order.
    kept: Vec<Def>,
    /// Where each is in `kept`, [`ABSENT`] for an absent one; `None` when all are there.
    at: Option<Vec<u32>>,
    /// The classes of which only the head is here ([`Defs::is_head`]), in order.
    heads: Vec<DefId>,
}

/// An absent definition's place.
pub(crate) const ABSENT: u32 = u32::MAX;

/// What an absent definition is read as.
static NONE: Def = Def::Absent;

impl Defs {
    /// `kept` in order, and where each definition is in it (`ABSENT`: nowhere). A list has one form,
    /// however it was made (two checks of one program are compared by it): `at` only where one is
    /// absent, and no absent one in `kept`.
    pub(crate) fn with_absent(kept: Vec<Def>, at: Vec<u32>) -> Self {
        debug_assert_eq!(at.iter().filter(|&&a| a != ABSENT).count(), kept.len());
        Defs::of(kept, Some(at))
    }

    fn of(mut kept: Vec<Def>, mut at: Option<Vec<u32>>) -> Self {
        if kept.iter().any(|d| matches!(d, Def::Absent)) {
            let at = at.get_or_insert_with(|| (0..kept.len() as u32).collect());
            let mut n = 0;
            for a in at.iter_mut().filter(|a| **a != ABSENT) {
                let there = !matches!(kept[*a as usize], Def::Absent);
                *a = if there { n } else { ABSENT };
                n += u32::from(there);
            }
            kept.retain(|d| !matches!(d, Def::Absent));
        }
        Defs {
            kept,
            at: at.filter(|at| at.contains(&ABSENT)),
            heads: vec![],
        }
    }

    /// The list, `heads` (in order) being the classes of which only the head is in it.
    pub fn with_heads(mut self, heads: Vec<DefId>) -> Self {
        debug_assert!(heads.is_sorted());
        self.heads = heads;
        self
    }

    /// Is class `d` here by its head alone: its name, its kind and how many type parameters it has,
    /// and *not* its fields? The program has no value of it, and to lay one out is an error of the
    /// compiler.
    pub fn is_head(&self, d: DefId) -> bool {
        self.heads.binary_search(&d).is_ok()
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.at.as_ref().map_or(self.kept.len(), Vec::len)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn get(&self, i: usize) -> Option<&Def> {
        match &self.at {
            None => self.kept.get(i),
            Some(at) => Some(self.kept.get(*at.get(i)? as usize).unwrap_or(&NONE)),
        }
    }

    /// Definition `i` to write; `None` for an absent one, as there is none to write. (So there is no
    /// `defs[i] = …`: a pass that writes has to say what it does about an absent one.)
    pub fn get_mut(&mut self, i: usize) -> Option<&mut Def> {
        match &self.at {
            None => self.kept.get_mut(i),
            Some(at) => self.kept.get_mut(*at.get(i)? as usize),
        }
    }

    pub fn push(&mut self, def: Def) {
        if let Some(at) = &mut self.at {
            at.push(self.kept.len() as u32);
        }
        self.kept.push(def);
    }

    /// The list with each definition at the place `to` says, of `len` places. One nobody takes has what `left`
    /// says of it, one of `before`'s.
    pub(crate) fn placed(
        self,
        to: &[DefId],
        len: usize,
        before: &Defs,
        left: impl Fn(usize) -> Def,
    ) -> Defs {
        let mut taken = vec![false; len];
        to.iter().for_each(|d| taken[d.0 as usize] = true);
        let mut heads: Vec<DefId> = self.heads.iter().map(|d| to[d.0 as usize]).collect();
        let stay = before.heads.iter().filter(|d| !taken[d.0 as usize]);
        heads.extend(stay);
        heads.sort_unstable();
        let mut placed: Vec<Option<Def>> = (0..len).map(|_| None).collect();
        let ids: Vec<DefId> = self.present().map(|(d, _)| d).collect();
        for (d, def) in ids.into_iter().zip(self.kept) {
            placed[to[d.0 as usize].0 as usize] = Some(def);
        }
        let defs = placed.into_iter().enumerate().map(|(i, d)| match d {
            Some(d) => d,
            None if taken[i] => Def::Absent,
            None => left(i),
        });
        defs.collect::<Defs>().with_heads(heads)
    }

    pub fn clear(&mut self) {
        *self = Defs::default();
    }

    /// Every definition, the absent ones too.
    #[inline]
    pub fn iter(&self) -> Iter<'_> {
        match &self.at {
            None => Iter::All(self.kept.iter()),
            Some(at) => Iter::Some(at.iter(), &self.kept),
        }
    }

    /// The definitions there are, with their ids: no absent one.
    pub fn present(&self) -> impl Iterator<Item = (DefId, &Def)> {
        let at = self.at.as_deref();
        let ids = (0..self.len()).filter(move |&i| at.is_none_or(|at| at[i] != ABSENT));
        ids.map(|i| DefId(i as u32)).zip(&self.kept)
    }

    /// [`Self::present`], to write.
    pub fn present_mut(&mut self) -> impl Iterator<Item = (DefId, &mut Def)> {
        let n = self.len();
        let at = self.at.as_deref();
        let ids = (0..n).filter(move |&i| at.is_none_or(|at| at[i] != ABSENT));
        ids.map(|i| DefId(i as u32)).zip(&mut self.kept)
    }
}

impl std::ops::Index<usize> for Defs {
    type Output = Def;

    #[inline]
    fn index(&self, i: usize) -> &Def {
        match &self.at {
            None => &self.kept[i],
            Some(at) => self.kept.get(at[i] as usize).unwrap_or(&NONE),
        }
    }
}

impl FromIterator<Def> for Defs {
    fn from_iter<I: IntoIterator<Item = Def>>(defs: I) -> Self {
        Vec::from_iter(defs).into()
    }
}

impl From<Vec<Def>> for Defs {
    fn from(kept: Vec<Def>) -> Self {
        Defs::of(kept, None)
    }
}

impl<'a> IntoIterator for &'a Defs {
    type Item = &'a Def;
    type IntoIter = Iter<'a>;

    fn into_iter(self) -> Iter<'a> {
        self.iter()
    }
}

/// [`Defs::iter`].
#[derive(Clone)]
pub enum Iter<'a> {
    All(std::slice::Iter<'a, Def>),
    Some(std::slice::Iter<'a, u32>, &'a [Def]),
}

impl<'a> Iterator for Iter<'a> {
    type Item = &'a Def;

    #[inline]
    fn next(&mut self) -> Option<&'a Def> {
        match self {
            Iter::All(defs) => defs.next(),
            Iter::Some(at, kept) => {
                let a = *at.next()?;
                Some(kept.get(a as usize).unwrap_or(&NONE))
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Iter::All(defs) => defs.size_hint(),
            Iter::Some(at, _) => at.size_hint(),
        }
    }

    /// Asked once which list it is, not for each definition.
    fn fold<B, F: FnMut(B, &'a Def) -> B>(self, init: B, mut f: F) -> B {
        match self {
            Iter::All(defs) => defs.fold(init, f),
            Iter::Some(at, kept) => {
                at.fold(init, |b, &a| f(b, kept.get(a as usize).unwrap_or(&NONE)))
            }
        }
    }
}

impl ExactSizeIterator for Iter<'_> {}

impl DoubleEndedIterator for Iter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        match self {
            Iter::All(defs) => defs.next_back(),
            Iter::Some(at, kept) => {
                let a = *at.next_back()?;
                Some(kept.get(a as usize).unwrap_or(&NONE))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hir::{ExternFnDef, TyId};

    fn named(name: &str) -> Def {
        Def::ExternFn(ExternFnDef {
            name: name.into(),
            symbol: name.into(),
            params: vec![],
            ret: TyId(0),
            is_async: false,
            host: None,
            c: None,
            is_decorator: false,
            span: velt_common::Span::DUMMY,
        })
    }

    fn name(d: &Def) -> &str {
        match d {
            Def::ExternFn(f) => &f.name,
            Def::Absent => "-",
            _ => "?",
        }
    }

    #[test]
    fn a_list_with_absent_ones_reads_as_a_list_of_all() {
        let kept = vec![named("a"), named("b")];
        let mut some = Defs::with_absent(kept, vec![ABSENT, 0, ABSENT, 1]);
        some.push(named("c"));
        let all: Defs = ["-", "a", "-", "b", "c"]
            .into_iter()
            .map(|n| if n == "-" { Def::Absent } else { named(n) })
            .collect();
        for defs in [&some, &all] {
            assert_eq!(defs.len(), 5);
            assert_eq!(defs.iter().len(), 5);
            assert_eq!(defs.iter().map(name).collect::<String>(), "-a-bc");
            assert_eq!(defs.iter().rev().map(name).collect::<String>(), "cb-a-");
            let mut one = defs.iter();
            let by_next: String = std::iter::from_fn(|| one.next()).map(name).collect();
            assert_eq!(by_next, "-a-bc");
            assert_eq!((0..5).map(|i| name(&defs[i])).collect::<String>(), "-a-bc");
            assert_eq!(defs.get(0).map(name), Some("-"));
            assert!(defs.get(5).is_none());
        }
        let present: Vec<(u32, &str)> = some.present().map(|(d, x)| (d.0, name(x))).collect();
        assert_eq!(present, [(1, "a"), (3, "b"), (4, "c")]);
        assert!(
            some.get_mut(0).is_none(),
            "an absent one has nothing to write"
        );
        for (d, x) in some.present_mut() {
            *x = named(&d.0.to_string());
        }
        assert_eq!(some.iter().map(name).collect::<String>(), "-1-34");
    }

    /// A check and a reload of one program make the list each its way, and are compared.
    #[test]
    fn a_list_has_one_form_however_it_was_made() {
        let same = |a: Defs, b: Defs| assert_eq!(format!("{a:?}"), format!("{b:?}"));
        let two = || vec![named("a"), named("b")];
        same(Defs::with_absent(two(), vec![0, 1]), two().into());
        let apart = Defs::with_absent(two(), vec![ABSENT, 0, ABSENT, 1]);
        let within = vec![Def::Absent, named("a"), Def::Absent, named("b")];
        same(apart.clone(), within.clone().into());
        same(apart, Defs::with_absent(within, vec![0, 1, 2, 3]));
        let part = vec![named("a"), Def::Absent, named("b")];
        let part = Defs::with_absent(part, vec![ABSENT, 0, 1, 2]);
        assert_eq!(part.iter().map(name).collect::<String>(), "-a-b");
        assert_eq!(part.present().count(), 2);
    }
}
