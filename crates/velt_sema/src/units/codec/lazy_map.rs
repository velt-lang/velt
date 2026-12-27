//! A map of a unit that its reader decodes on first read ([`LazyMap`], #2943): the entries the
//! unit saved stay encoded ([`LazyValue`]) until a lookup needs them, and what a later unit's
//! check inserts goes beside them. A check that only inserts, or never asks, doesn't decode them.

use std::hash::Hash;

use rustc_hash::FxHashMap;

use super::lazy_value::LazyValue;
use super::{Codec, Reader, Writer};

/// A map whose saved entries ([`Self::saved`]) a unit's reader decodes on the first lookup, with
/// the entries inserted since ([`Self::added`]), which win over saved ones of the same key.
pub(crate) struct LazyMap<K, V> {
    saved: LazyValue<FxHashMap<K, V>>,
    added: FxHashMap<K, V>,
}

impl<K, V> Clone for LazyMap<K, V>
where
    K: Codec + Hash + Eq + Clone,
    V: Codec + Clone,
{
    fn clone(&self) -> Self {
        LazyMap {
            saved: self.saved.clone(),
            added: self.added.clone(),
        }
    }
}

impl<K, V> Default for LazyMap<K, V>
where
    K: Codec + Hash + Eq + Clone,
    V: Codec + Clone,
{
    fn default() -> Self {
        LazyMap {
            saved: LazyValue::default(),
            added: FxHashMap::default(),
        }
    }
}

impl<K, V> LazyMap<K, V>
where
    K: Codec + Hash + Eq + Clone,
    V: Codec + Clone,
{
    /// The value of `k`: inserted since, else saved (decoding the saved entries the first time).
    pub(crate) fn get(&self, k: &K) -> Option<&V> {
        self.added.get(k).or_else(|| self.saved.get().get(k))
    }

    /// Set `k` to `v`, without decoding the saved entries.
    pub(crate) fn insert(&mut self, k: K, v: V) {
        self.added.insert(k, v);
    }

    /// Every entry: those inserted since, then the saved ones they don't replace.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        let saved = self.saved.get().iter();
        (self.added.iter()).chain(saved.filter(|(k, _)| !self.added.contains_key(k)))
    }

    /// The map's entries in one map, as a unit saves them.
    fn merged(&self) -> FxHashMap<K, V> {
        let mut all = self.saved.get().clone();
        all.extend(self.added.iter().map(|(k, v)| (k.clone(), v.clone())));
        all
    }
}

impl<K, V> Codec for LazyMap<K, V>
where
    K: Codec + Hash + Eq + Clone,
    V: Codec + Clone,
{
    fn enc(&self, w: &mut Writer) {
        LazyValue::ready(self.merged()).enc(w);
    }

    fn dec(r: &mut Reader) -> Self {
        LazyMap {
            saved: Codec::dec(r),
            added: FxHashMap::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::super::Arena;
    use super::*;

    fn map() -> LazyMap<u32, String> {
        let mut m = LazyMap::default();
        for i in 0..50u32 {
            m.insert(i, format!("v{i}"));
        }
        m
    }

    #[test]
    fn a_unit_s_map_answers_as_it_did_and_takes_more() {
        let mut w = Writer::new();
        map().enc(&mut w);
        9u32.enc(&mut w);
        let (bytes, files) = w.finish();
        let (bytes, files) = (Rc::new(bytes.into()), Rc::new(files));
        let arena = Arena::default();
        // SAFETY: what is decoded is dropped in this function, before `arena`.
        let mut r = unsafe { Reader::over_unit(&bytes, 0, &files, &arena) };
        let mut back: LazyMap<u32, String> = Codec::dec(&mut r);
        assert_eq!(u32::dec(&mut r), 9, "what follows is read after it");
        assert!(r.done());
        back.insert(3, "new".into());
        back.insert(70, "added".into());
        assert!(!back.saved.decoded(), "inserting decodes nothing");
        assert_eq!(
            back.get(&3).map(String::as_str),
            Some("new"),
            "an insert wins"
        );
        assert_eq!(
            back.get(&4).map(String::as_str),
            Some("v4"),
            "a saved entry"
        );
        assert_eq!(back.get(&70).map(String::as_str), Some("added"));
        assert_eq!(back.get(&99), None);
        let mut all: Vec<(u32, String)> = back.iter().map(|(k, v)| (*k, v.clone())).collect();
        all.sort();
        assert_eq!(all.len(), 51, "each key once");
        assert!(all.contains(&(3, "new".into())));
    }
}
