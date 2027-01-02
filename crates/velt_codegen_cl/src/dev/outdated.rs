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
    /// The table the program has, which is never freed: a thread may be reading it.
    table: &'static [u64],
    /// By the name of a function: the closures lowering makes to give it another type, which call it by name
    /// and hold nothing. Each is asked as the function is.
    named_wrappers: FxHashMap<String, FxHashSet<String>>,
}

/// The function that the closure `name` is in: all closures of one are numbered in a row, those within others
/// too, so the name doesn't say which it is in ([`DevSession::made_by`] does).
fn around(name: &str) -> Option<&str> {
    Some(&name[..name.find("::{closure#")?])
}

/// Are the first `n` bytes of `symbol` a function's whole name: is what follows nothing, an instance's types or
/// place (`_T…`), or a part's name (`$poll`)?
fn is_named(symbol: &str, n: usize) -> bool {
    matches!(symbol.as_bytes().get(n), Some(b'_' | b'$')) || symbol.len() == n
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
        // What is said of each function, by what its symbol begins with.
        let mut asked: FxHashMap<String, Vec<[u64; 3]>> = FxHashMap::default();
        let mut say = |name: &str, says: [u64; 3]| {
            let of = asked.entry(velt_vir::mangle::mangle(name)).or_default();
            of.push(says);
        };
        for (name, swap) in &known.left {
            say(name, [LEFT, 0, 0]);
            let living = self.static_atomics.get(&velt_vir::tls::living_word(name));
            let Some(living) = living else { continue };
            let living = std::ptr::from_ref::<std::sync::atomic::AtomicU64>(living) as u64;
            let within = known.makers.get(name).into_iter().flatten();
            for made in around(name).into_iter().chain(within.map(String::as_str)) {
                let wrappers = known.named_wrappers.get(made).into_iter().flatten();
                for maker in std::iter::once(made).chain(wrappers.map(String::as_str)) {
                    say(maker, [MADE, u64::from(*swap), living]);
                }
            }
        }
        let mut lengths: Vec<usize> = asked.keys().map(String::len).collect();
        lengths.sort_unstable();
        lengths.dedup();
        let mut entries = vec![];
        for (key, (_, address)) in &self.slots {
            let at = *address as u64;
            if let Some(held) = wraps(key) {
                entries.push([at, WRAPS, held, 0]);
            }
            let ends = key.starts_with(ENV_DROP);
            let symbol = roles::within(key);
            let names = lengths.iter().filter(|&&n| is_named(symbol, n));
            for says in names.filter_map(|&n| asked.get(&symbol[..n])).flatten() {
                if ends == (says[0] == LEFT) {
                    entries.push([at, says[0], says[1], says[2]]);
                }
            }
        }
        entries.sort_unstable();
        entries.dedup();
        let mut table = vec![entries.len() as u64];
        table.extend(entries.into_iter().flatten());
        if known.table != table {
            known.table = Vec::leak(table);
            word.store(known.table.as_ptr() as u64, Ordering::Release);
        }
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
    fn a_symbol_is_of_the_function_it_begins_with() {
        let name = velt_vir::mangle::mangle("a::{closure#1}");
        for (rest, is) in [
            ("", true),
            ("$poll", true),
            ("_T3f64", true),
            ("N1b", false),
        ] {
            assert_eq!(is_named(&format!("{name}{rest}"), name.len()), is, "{rest}");
        }
        let ten = velt_vir::mangle::mangle("a::{closure#10}");
        assert!(!ten.starts_with(&name) || !is_named(&ten, name.len()));
        assert!(!is_named("_V1a", 9));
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
