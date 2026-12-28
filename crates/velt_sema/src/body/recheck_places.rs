//! Where the additions of bodies that are checked again stood in each list of the context
//! (`recheck::forget_all`), and the new ones put there: the passes after the bodies' check walk
//! these lists, and make types and definitions in the order they meet things. At the ends of the
//! lists, the same entries would give those other numbers than in the kept check
//! (`made_again.rs`).

use super::records::{drop_own, drop_where, Own};
use super::Lens;
use crate::ctx::Ctx;

/// The places in one list: before which of the entries left how many were, in order; and how many
/// were left.
#[derive(Clone, Default)]
pub(in crate::body) struct Places {
    at: Vec<(usize, usize)>,
    left: usize,
}

/// By list, in the order of [`each_list`].
pub(in crate::body) type ListPlaces = Vec<Places>;

/// What is done with each list: `len` is its length at a moment of the check.
pub(super) trait PerList {
    fn list<T>(&mut self, v: &mut Vec<T>, len: &dyn Fn(&Lens) -> usize);
}

/// The lists of what a body's check adds that nothing but its order ties to it. Not the
/// diagnostics: a reload finds the new ones at the end (`kept::check_again`).
pub(super) fn each_list(cx: &mut Ctx, f: &mut impl PerList) {
    f.list(&mut cx.throw_checks, &|l| l.throw_checks as usize);
    f.list(&mut cx.fn_sites.value_stores, &|l| l.value_stores as usize);
    f.list(&mut cx.thread_local_uses, &|l| l.thread_local_uses as usize);
    f.list(&mut cx.fresh_checks, &|l| l.fresh_checks as usize);
    f.list(&mut cx.ctor_this_calls, &|l| l.this_calls as usize);
    f.list(&mut cx.key_orders, &|l| l.key_orders as usize);
    f.list(&mut cx.literal_orders, &|l| l.literal_orders as usize);
    f.list(&mut cx.param_field_writes, &|l| l.param_writes as usize);
    f.list(&mut cx.param_proxy_targets, &|l| l.param_proxies as usize);
    f.list(&mut cx.fn_hiding, &|l| l.fn_hiding as usize);
    f.list(&mut cx.whole.into, &|l| l.whole_into as usize);
    let c = &mut cx.object_copies;
    f.list(&mut c.copies, &|l| l.copies as usize);
    f.list(&mut c.writes, &|l| l.writes as usize);
    f.list(&mut c.seen, &|l| l.seen as usize);
    f.list(&mut c.in_optional, &|l| l.in_optional as usize);
    f.list(&mut c.null_literals, &|l| l.null_literals as usize);
    f.list(&mut c.record_writes, &|l| l.record_writes as usize);
    f.list(&mut c.view_casts, &|l| l.view_casts as usize);
    f.list(&mut c.frozen, &|l| l.frozen as usize);
    f.list(&mut c.defines, &|l| l.defines as usize);
    f.list(&mut c.left_out.made, &|l| l.left_out as usize);
    f.list(&mut cx.fn_values, &|l| l.fn_values as usize);
    f.list(&mut cx.asked_facts, &|l| l.asked as usize);
    f.list(&mut cx.iface_writes.part_sites, &|l| l.part_sites as usize);
    f.list(&mut cx.iface_writes.write_sites, &|l| {
        l.write_sites as usize
    });
    f.list(&mut cx.iface_writes.setterless, &|l| l.setterless as usize);
}

/// The bodies' own additions to the list whose length the function given tells.
type OwnIn<'a> = dyn Fn(&dyn Fn(&Lens) -> usize) -> Vec<Own> + 'a;

/// Drops the bodies' own additions.
pub(super) struct Forget<'a> {
    pub own: &'a OwnIn<'a>,
    pub places: ListPlaces,
}

impl PerList for Forget<'_> {
    fn list<T>(&mut self, v: &mut Vec<T>, len: &dyn Fn(&Lens) -> usize) {
        self.dropped(v, len, |_| true);
    }
}

impl Forget<'_> {
    /// [`PerList::list`], but for the entries that don't `go`; gives those that went.
    pub fn dropped<T>(
        &mut self,
        v: &mut Vec<T>,
        len: &dyn Fn(&Lens) -> usize,
        go: impl Fn(&T) -> bool,
    ) -> Vec<T> {
        let (gone, at) = drop_own(v, &(self.own)(len), go);
        self.places.push(Places { at, left: v.len() });
        gone
    }

    /// Drops the entries of `v`, a list of what every body can find, that are `mine`; gives them.
    pub fn found<T>(&mut self, v: &mut Vec<T>, mine: impl Fn(&T) -> bool) -> Vec<T> {
        let (gone, at) = drop_where(v, 0, |_, x| mine(x));
        self.places.push(Places { at, left: v.len() });
        gone
    }
}

/// Puts what was added since back where the dropped entries stood.
pub(super) struct PutBack(pub std::vec::IntoIter<Places>);

impl PerList for PutBack {
    fn list<T>(&mut self, v: &mut Vec<T>, _: &dyn Fn(&Lens) -> usize) {
        self.back(v);
    }
}

impl PutBack {
    pub fn back<T>(&mut self, v: &mut Vec<T>) {
        let Some(Places { at, left }) = self.0.next() else {
            return;
        };
        let Some(&(last, _)) = at.last().filter(|_| left < v.len()) else {
            return;
        };
        let mut new = v.split_off(left).into_iter();
        let mut at = at.into_iter().peekable();
        let old = std::mem::take(v);
        let n = old.len();
        let mut old = old.into_iter();
        for i in 0..=n {
            while let Some((_, count)) = at.next_if(|(p, _)| *p == i) {
                v.extend(new.by_ref().take(count));
            }
            // More than there were: with the last of them.
            if i == last {
                v.extend(new.by_ref());
            }
            v.extend(old.next());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `old` without the entries in `own`, `new` added, and these put back.
    fn again(old: &str, own: &[Own], new: &str) -> String {
        let mut v: Vec<char> = old.chars().collect();
        let (_, at) = drop_own(&mut v, own, |c| *c != 'K');
        let left = v.len();
        v.extend(new.chars());
        PutBack(vec![Places { at, left }].into_iter()).back(&mut v);
        v.into_iter().collect()
    }

    #[test]
    fn what_is_added_again_stands_where_it_stood() {
        // A body's entries around those of one it checked meanwhile, and one that stays.
        let own = [(1, 6, vec![(2, 4)])];
        assert_eq!(again("abccdKe", &own, "BD"), "aBccDKe");
        assert_eq!(again("abccdKe", &own, "BDXY"), "aBccDXYKe");
        assert_eq!(again("abccdKe", &own, "B"), "aBccKe");
        assert_eq!(again("abccdKe", &own, ""), "accKe");
        // Two bodies, at the start and at the end.
        let two = [(0, 1, vec![]), (3, 4, vec![])];
        assert_eq!(again("abcd", &two, "AD"), "AbcD");
        // Nothing was there: at the end, as in a first check.
        assert_eq!(again("ab", &[(1, 1, vec![])], "X"), "abX");
    }
}
