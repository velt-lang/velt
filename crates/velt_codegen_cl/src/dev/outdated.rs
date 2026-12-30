//! What `velt/dev`'s `outdated` asks (std/dev/outdated.velt): which closures the swaps left with their
//! old code ([`DevSession::may_leave`]), by the addresses a function value holds. The program looks them up in a
//! table, on any of its threads, so nothing here is called or waited for; its address is in a static atomic of the
//! session. A program that doesn't ask has none made.
//!
//! An entry says of a function's address, which is its trampoline's and stays for the session:
//! - [`LEFT`]: an environment that this function gives back is a closure's that was left;
//! - [`MADE`]: this function's code made one, which a swap left, and where the living ones of it are counted
//!   (velt_vir `lower/closure/living.rs`);
//! - [`WRAPS`]: an environment that this function gives back is of a closure lowering makes to give a
//!   function another type, and where it holds that function.

use std::sync::atomic::Ordering;

use rustc_hash::{FxHashMap, FxHashSet};

use super::{roles, DevSession};

/// The word of std/dev/outdated.velt, as `tls::stable_id` takes its name.
const OLD: &str = "std/dev/outdated::OLD:U64";

const LEFT: u64 = 0;
const MADE: u64 = 1;
const WRAPS: u64 = 2;

/// What gives back an environment, in its symbol.
const ENV_DROP: &str = "_Genv_drop";

/// What a session knows for [`DevSession::tell_outdated`].
#[derive(Default)]
pub(super) struct Outdated {
    /// The closures the version being taken in may leave.
    leaving: Vec<String>,
    /// The closures that the code of each left one's makers is: those it was written in.
    makers: FxHashMap<String, Vec<String>>,
    /// Those that were left, each with the number of its swap.
    left: Vec<(String, u32)>,
    /// The functions seen so far, by the name of the source's function each is of: whether it gives back its
    /// environments, and its address.
    named: FxHashMap<String, Vec<(bool, u64)>>,
    seen: FxHashSet<usize>,
    /// The entries of the wrappers seen so far.
    wraps: Vec<[u64; 4]>,
    /// By the name of a function: the closures lowering makes to give it another type, which call it by name
    /// and hold nothing. Each is asked as the function is.
    named_wrappers: FxHashMap<String, FxHashSet<String>>,
}

/// The function that the closure `name` is in: all closures of one are numbered in a row, those within others
/// too, so the name doesn't say which it is in ([`DevSession::made_by`] does).
fn around(name: &str) -> Option<&str> {
    Some(&name[..name.find("::{closure#")?])
}

/// Where the environment that `symbol` gives back holds the function it wraps, if it is a wrapper's.
fn wraps(symbol: &str) -> Option<u64> {
    let at = symbol.strip_prefix(velt_vir::ENV_DROP_WRAPPER)?;
    at.split('_').next()?.parse().ok()
}

impl DevSession {
    /// The closures the next version may lack: of them, those that no swap before left (a closure's name is
    /// its own for good).
    pub(super) fn outdated_may_be(&mut self, closures: &[String]) {
        let known = |c: &&String| self.outdated.left.iter().any(|(left, _)| left == *c);
        let new = closures.iter().filter(|c| !known(c)).cloned();
        self.outdated.leaving = new.collect();
    }

    /// The closures the next version may lack, each with those it was written in, whose code made it.
    pub fn made_by(&mut self, makers: Vec<(String, Vec<String>)>) {
        for (of, makers) in makers {
            self.outdated.makers.entry(of).or_insert(makers);
        }
    }

    /// The closures of a version that stand for a function of the source as another type, each with the name of
    /// that function.
    pub fn stand_for(&mut self, wrappers: &[(String, String)]) {
        for (wrapper, function) in wrappers {
            let of = self.outdated.named_wrappers.entry(function.clone());
            of.or_default().insert(wrapper.clone());
        }
    }

    /// Swap number `swap` is in place: its table, before the program hears of it.
    pub(super) fn tell_outdated(&mut self, swap: u32) {
        let leaving = std::mem::take(&mut self.outdated.leaving);
        (self.outdated.left).extend(leaving.into_iter().map(|name| (name, swap)));
        let word = self.static_atomics.get(&velt_vir::tls::stable_id(OLD));
        let Some(word) = word.filter(|_| !self.outdated.left.is_empty()) else {
            return;
        };
        let known = &mut self.outdated;
        for (key, (_, address)) in &self.slots {
            if !known.seen.insert(*address) {
                continue;
            }
            let ends = key.starts_with(ENV_DROP);
            if let Some(at) = wraps(key) {
                known.wraps.push([*address as u64, WRAPS, at, 0]);
            }
            // Of a generic one, whichever instance.
            let shown = roles::display(roles::within(key));
            let name = match shown.rfind("::{closure#").zip(shown.rfind('}')) {
                Some((from, to)) if from < to => &shown[..=to],
                _ => shown.split('<').next().unwrap_or(&shown),
            };
            (known.named.entry(name.to_string()).or_default()).push((ends, *address as u64));
        }
        let mut entries = known.wraps.clone();
        for (name, swap) in &known.left {
            let of = |name: &str, ends: bool| {
                let all = known.named.get(name).into_iter().flatten();
                all.filter(move |f| f.0 == ends).map(|f| f.1)
            };
            entries.extend(of(name, true).map(|at| [at, LEFT, 0, 0]));
            let living = self.static_atomics.get(&velt_vir::tls::living_word(name));
            let Some(living) = living else { continue };
            let living = std::ptr::from_ref::<std::sync::atomic::AtomicU64>(living) as u64;
            let within = known.makers.get(name).into_iter().flatten();
            for made in around(name).into_iter().chain(within.map(String::as_str)) {
                let wrappers = known.named_wrappers.get(made).into_iter().flatten();
                for asked in std::iter::once(made).chain(wrappers.map(String::as_str)) {
                    entries.extend(of(asked, false).map(|at| [at, MADE, u64::from(*swap), living]));
                }
            }
        }
        entries.sort_unstable();
        let mut table = vec![entries.len() as u64];
        table.extend(entries.into_iter().flatten());
        // Never freed: a thread of the program may be reading the one before.
        let table: &'static [u64] = Vec::leak(table);
        word.store(table.as_ptr() as u64, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closure_is_of_the_function_its_name_begins_with() {
        assert_eq!(around("page::Page::{closure#3}"), Some("page::Page"));
        assert_eq!(around("main"), None);
    }

    #[test]
    fn a_wrapper_says_where_its_function_is() {
        let wrapper = format!(
            "{}24__V4mainN9_7bclosure_230_7d",
            velt_vir::ENV_DROP_WRAPPER
        );
        assert!(wrapper.starts_with(ENV_DROP));
        assert_eq!(wraps(&wrapper), Some(24));
        assert_eq!(wraps("_Genv_drop__V4mainN9_7bclosure_230_7d"), None);
        assert_eq!(roles::within(&wrapper), "_V4mainN9_7bclosure_230_7d");
    }
}
