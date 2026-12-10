//! A group's entry in the cache, and the checking mode (`VELT_OPT_CACHE_CHECK=1`): every keyed
//! group of the lowered program is looked up once the program is optimized, a hit must hold the
//! very bytes this run produced or the build stops with an ICE, and a miss is stored. Nothing is
//! spliced yet: the mode shows whether the keys cover everything the pipeline reads, over the
//! goldens and the benchmark programs, before any build trusts them.
//!
//! An entry holds, for each member present after optimization (by symbol), its final body as the
//! codec writes it, and the functions the optimizer made that those bodies refer to (clones such
//! as `f$present` and `f$spec_…`, heap wrappers), directly or through each other: what made them
//! is the group that refers to them. A member the optimizer removed (inlined into its callers
//! and left without calls) is left out: whether it stays depends on its callers, which the key
//! doesn't cover, and a splice would take such a member from its callers' run. The check compares
//! the functions both the entry and this run have.

use std::collections::{HashMap, HashSet};

use velt_vir::fingerprint::Fingerprint;
use velt_vir::vir::Program;

use super::keys::{groups, references, Group};
use super::{encode_function, version, Names};
use crate::{OptCache, Served};

/// Whether the checking mode is on.
pub(crate) fn checking() -> bool {
    std::env::var_os("VELT_OPT_CACHE_CHECK").is_some_and(|v| !v.is_empty() && v != "0")
}

/// The keyed groups of the lowered program, by their members' symbols (functions are renumbered
/// and removed while the program is optimized).
pub(crate) struct Lowered {
    groups: Vec<(Fingerprint, Vec<String>)>,
    /// Every function of the lowered program: a function of the optimized one that is not among
    /// them was made by the optimizer.
    symbols: HashSet<String>,
}

impl Lowered {
    pub(crate) fn of(program: &Program, served: Served) -> Lowered {
        let params = crate::numrep::params::of(&program.funcs, &program.statics);
        let groups = groups(program, &params, served)
            .into_iter()
            .filter_map(|Group { members, key }| {
                let mut symbols: Vec<String> = (members.iter())
                    .map(|&m| program.funcs[m].symbol.clone())
                    .collect();
                symbols.sort();
                Some((key?, symbols))
            })
            .collect();
        let symbols = program.funcs.iter().map(|f| f.symbol.clone()).collect();
        Lowered { groups, symbols }
    }

    /// The key of the group `symbol` belongs to.
    #[cfg(test)]
    pub(crate) fn key_of(&self, symbol: &str) -> Option<Fingerprint> {
        (self.groups.iter())
            .find(|(_, members)| members.iter().any(|m| m == symbol))
            .map(|(k, _)| *k)
    }
}

/// What the check found, for the build's report.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Checked {
    pub(crate) hits: usize,
    pub(crate) stored: usize,
    /// The size of every keyed group's entry as written, hit or stored.
    pub(crate) bytes: usize,
    /// The functions of the optimized program, and those in an entry.
    pub(crate) funcs: usize,
    pub(crate) cached_funcs: usize,
}

/// `VELT_OPT_CACHE_REPORT=<file>`: one line per optimized program with what the check found,
/// appended to the file (tests read it; the build's own output stays as without the check).
pub(crate) fn report(done: &Checked) {
    let Some(path) = std::env::var_os("VELT_OPT_CACHE_REPORT") else {
        return;
    };
    let line = format!(
        "hits={} stored={} bytes={} funcs={} cached_funcs={}\n",
        done.hits, done.stored, done.bytes, done.funcs, done.cached_funcs
    );
    use std::io::Write as _;
    if let Ok(mut file) = (std::fs::OpenOptions::new().create(true).append(true)).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

/// The entry of a group: `(symbol, bytes)` per function, in symbol order.
pub(crate) type Entry = Vec<(String, Vec<u8>)>;

/// The entry of the group `members` in the optimized `program` (module docs); `None` when one
/// of its functions can't be written (one describing variables).
pub(crate) fn entry(
    program: &Program,
    names: &Names,
    index: &HashMap<&str, usize>,
    lowered: &HashSet<String>,
    members: &[String],
) -> Option<Entry> {
    let mut take: Vec<usize> = members
        .iter()
        .filter_map(|s| index.get(s.as_str()).copied())
        .collect();
    let mut seen: HashSet<usize> = take.iter().copied().collect();
    let mut i = 0;
    while i < take.len() {
        for r in references(program, take[i]) {
            if !lowered.contains(&program.funcs[r].symbol) && seen.insert(r) {
                take.push(r);
            }
        }
        i += 1;
    }
    let mut out: Entry = Vec::with_capacity(take.len());
    for f in take {
        let func = &program.funcs[f];
        out.push((func.symbol.clone(), encode_function(names, func)?));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Some(out)
}

/// An entry as stored: the codec's version, then each function's symbol and bytes.
pub(crate) fn write_entry(entry: &Entry) -> Vec<u8> {
    let mut out = version().to_le_bytes().to_vec();
    out.extend_from_slice(&(entry.len() as u64).to_le_bytes());
    for (symbol, bytes) in entry {
        out.extend_from_slice(&(symbol.len() as u64).to_le_bytes());
        out.extend_from_slice(symbol.as_bytes());
        out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        out.extend_from_slice(bytes);
    }
    out
}

/// [`write_entry`] back; `None` for another version or cut bytes.
pub(crate) fn read_entry(bytes: &[u8]) -> Option<Entry> {
    let mut at = 0usize;
    let mut take = |n: usize| -> Option<&[u8]> {
        let s = bytes.get(at..at.checked_add(n)?)?;
        at += n;
        Some(s)
    };
    let word = |s: &[u8]| -> Option<u64> { Some(u64::from_le_bytes(s.try_into().ok()?)) };
    if u128::from_le_bytes(take(16)?.try_into().ok()?) != version() {
        return None;
    }
    let count = word(take(8)?)?;
    let mut out = Vec::new();
    for _ in 0..count {
        let n = usize::try_from(word(take(8)?)?).ok()?;
        let symbol = String::from_utf8(take(n)?.to_vec()).ok()?;
        let n = usize::try_from(word(take(8)?)?).ok()?;
        out.push((symbol, take(n)?.to_vec()));
    }
    (at == bytes.len()).then_some(out)
}

/// The key an entry is stored under: the group's, and the inliner's share for library functions.
pub(crate) fn entry_key(group: Fingerprint, share: (u64, u64)) -> Vec<u8> {
    [
        &group.to_le_bytes()[..],
        &share.0.to_le_bytes(),
        &share.1.to_le_bytes(),
    ]
    .concat()
}

/// The checking mode over the optimized `program` (module docs); panics with an ICE naming the
/// group and the first function whose bytes differ from its hit's. `share` is the inliner's share
/// for library functions (`inline::Budget::library_share`), which [`entry_key`] adds.
pub(crate) fn check(
    program: &Program,
    lowered: &Lowered,
    share: (u64, u64),
    cache: &dyn OptCache,
) -> Checked {
    let names = Names::of(program);
    let index: HashMap<&str, usize> = (program.funcs.iter().enumerate())
        .map(|(i, f)| (f.symbol.as_str(), i))
        .collect();
    let mut done = Checked {
        funcs: program.funcs.len(),
        ..Checked::default()
    };
    for (key, members) in &lowered.groups {
        let Some(fresh) = entry(program, &names, &index, &lowered.symbols, members) else {
            continue;
        };
        let written = write_entry(&fresh);
        done.bytes += written.len();
        done.cached_funcs += fresh.len();
        let key = entry_key(*key, share);
        let Some(stored) = cache.get(&key).as_deref().and_then(read_entry) else {
            cache.put(&key, &written);
            done.stored += 1;
            continue;
        };
        done.hits += 1;
        let theirs: HashMap<&str, &[u8]> = (stored.iter())
            .map(|(s, b)| (s.as_str(), b.as_slice()))
            .collect();
        for (symbol, bytes) in &fresh {
            if let Some(&old) = theirs.get(symbol.as_str()) {
                if old != bytes.as_slice() {
                    panic!(
                        "ICE: the optimized-VIR cache's entry for the group of `{}` differs from \
                         this build's optimization at `{symbol}` (VELT_OPT_CACHE_CHECK): the \
                         group's key misses something the optimizer read{}",
                        members[0],
                        first_difference(program, &index, symbol, old)
                    );
                }
            }
        }
    }
    done
}

/// Where `symbol`'s optimized body and the bytes `old` decoded into this program first differ, as
/// text for the ICE.
fn first_difference(
    program: &Program,
    index: &HashMap<&str, usize>,
    symbol: &str,
    old: &[u8],
) -> String {
    let want = format!("{:#?}", program.funcs[index[symbol]]);
    let resolve = super::Resolve::of(program);
    let Some(got) = super::decode_function(&resolve, old) else {
        return " (the stored body names something this program lacks)".into();
    };
    let got = format!("{got:#?}");
    // `VELT_OPT_CACHE_DIFF=<dir>`: both bodies whole, to see what the key missed.
    if let Some(dir) = std::env::var_os("VELT_OPT_CACHE_DIFF") {
        let dir = std::path::Path::new(&dir);
        let name: String = (symbol.chars().take(80))
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join(format!("{name}.build.txt")), &want);
        let _ = std::fs::write(dir.join(format!("{name}.entry.txt")), &got);
    }
    let (w, g): (Vec<&str>, Vec<&str>) = (want.lines().collect(), got.lines().collect());
    let at = (w.iter().zip(&g)).position(|(a, b)| a != b);
    let at = at.unwrap_or(w.len().min(g.len()));
    format!(
        ": at line {at} of the body, this build has `{}`, the entry `{}`",
        w.get(at).map_or("(end)", |l| l.trim()),
        g.get(at).map_or("(end)", |l| l.trim())
    )
}
