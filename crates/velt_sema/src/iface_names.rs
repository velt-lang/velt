//! What a program calls the interfaces sema makes: of a generic function type (`crate::generic_fns`), an
//! intersection, a `Pick` or an object bound (`crate::synth_ifaces`, `crate::intersection_members`), an
//! object literal. They have no name of their own but their text as a diagnostic shows it, and two types
//! can share that: it leaves out what the type parameters of a generic function type extend, and the
//! modules of the classes it names. The symbols of the code made for a type are made of its name, so a
//! function of one name had two bodies, in two programs or beside each other (#7066).
//!
//! The name in the program is the text and a digest of the members (`Ctx::canon_iface_digest`). The digest
//! is the same in every program; the text has the letters of the type parameters the program wrote first,
//! so one type can have two names in two programs, never two types one. Two types of a program alike in all
//! of that (each spelling of `{ on: () => void }` as a bound is a type of its own) have a number too, the
//! second `#2`.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::DefId;

/// Is `name` a text, not the qualified name of a declaration?
pub(crate) fn is_text(name: &str) -> bool {
    name.contains(['(', '{', '<', '&', ' '])
}

/// The names of the interfaces that are to be built and have a text for one. `built(i)`: definition `i`
/// is to be; the others are std's unit's, which have theirs.
pub(crate) fn names(cx: &Ctx, built: impl Fn(usize) -> bool) -> FxHashMap<DefId, String> {
    let text = |i: usize| match &cx.info[i] {
        DefInfo::Iface(d) if is_text(&d.qual_name) => Some(d.qual_name.as_str()),
        _ => None,
    };
    let own: Vec<(DefId, &str)> = (0..cx.info.len())
        .filter(|&i| built(i))
        .filter_map(|i| Some((DefId(i as u32), text(i)?)))
        .collect();
    if own.is_empty() {
        return FxHashMap::default();
    }
    let named = |d: DefId, text: &str| format!("{text}@{:016x}", cx.canon_iface_digest(d));
    let mut taken: FxHashMap<String, u32> = FxHashMap::default();
    // Those of the unit with one of these texts: its own interfaces are few, and known without reading
    // its definitions.
    for d in cx.made_ifaces().filter(|d| !built(d.0 as usize)) {
        if let Some(t) = text(d.0 as usize).filter(|t| own.iter().any(|(_, o)| o == t)) {
            *taken.entry(named(d, t)).or_default() += 1;
        }
    }
    let name = |(d, text): (DefId, &str)| {
        let mut name = named(d, text);
        let n = taken.entry(name.clone()).or_default();
        *n += 1;
        if *n > 1 {
            name.push_str(&format!("#{n}"));
        }
        (d, name)
    };
    own.into_iter().map(name).collect()
}

impl Ctx<'_> {
    /// The interfaces sema made that have a text for a name.
    fn made_ifaces(&self) -> impl Iterator<Item = DefId> + '_ {
        let mut all: Vec<DefId> = (self.generic_fns.interfaces())
            .chain(self.synth_ifaces.interfaces())
            .chain(self.part_ifaces.interfaces())
            .chain(self.literal_ifaces.iter().copied())
            .collect();
        all.sort_unstable_by_key(|d| d.0);
        all.dedup();
        all.into_iter()
    }
}

#[cfg(test)]
#[path = "iface_names_tests.rs"]
mod tests;
