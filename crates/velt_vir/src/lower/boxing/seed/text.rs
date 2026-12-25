//! A seed as text, which a debug build leaves in the build cache for the program's next one.
//!
//! One name to a line behind a letter that says what it is. A name with a line break in it is left
//! out: a seed may miss names, which the next build then finds again.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use velt_sema::hir::Nothing;

use super::{CountedSeed, Made, FLAG_COUNT};

/// Can `name` stand on a line?
fn one_line(name: &str) -> bool {
    !name.contains(['\n', '\r'])
}

impl CountedSeed {
    /// The seed as text ([`CountedSeed::from_text`]): what `Cx::with_seed` reads of it, but the
    /// types that may hold a proxy, which a program that makes one finds again.
    pub fn to_text(&self) -> String {
        // Every field, so that a new one cannot be forgotten here.
        let CountedSeed {
            types,
            made,
            defs,
            flags,
            any_walked,
            collections_run_code,
            any_call_keys,
            any_write_keys,
            iface_tables,
            proxies: _,
            no_await_steps,
            unseeded_types: _,
            unseeded_defs: _,
            unseeded_flags: _,
            known: _,
            shapes: _,
        } = self;
        let mut out = String::new();
        let mut set = |kind: char, names: &BTreeSet<String>| {
            let _ = writeln!(out, "{kind}");
            for n in names.iter().filter(|n| one_line(n)) {
                let _ = writeln!(out, " {n}");
            }
        };
        types.iter().for_each(|s| set('t', s));
        defs.iter().for_each(|s| set('d', s));
        set('c', any_call_keys);
        set('w', any_write_keys);
        for (name, (what, parts)) in made {
            let class = match what {
                Made::Class(class) => class.as_str(),
                _ => "",
            };
            if ![name, class]
                .into_iter()
                .chain(parts.iter().map(String::as_str))
                .all(one_line)
            {
                continue;
            }
            let _ = match what {
                Made::Class(class) => writeln!(out, "m{name}\nC{class}"),
                Made::Array => writeln!(out, "m{name}\nA"),
                Made::Option(Nothing::Null) => writeln!(out, "m{name}\nN"),
                Made::Option(Nothing::Undefined) => writeln!(out, "m{name}\nU"),
                Made::Option(Nothing::Both) => writeln!(out, "m{name}\nB"),
                Made::Tuple => writeln!(out, "m{name}\nT"),
            };
            parts.iter().for_each(|p| {
                let _ = writeln!(out, "p{p}");
            });
        }
        for (iface, index, ty) in iface_tables {
            if one_line(iface) && one_line(ty) {
                let _ = writeln!(out, "i{index}\nI{iface}\nJ{ty}");
            }
        }
        let bits = flags
            .iter()
            .chain([any_walked, collections_run_code, no_await_steps]);
        let bits: String = bits.map(|&f| if f { '1' } else { '0' }).collect();
        let _ = writeln!(out, "f{bits}");
        out
    }

    /// The seed [`CountedSeed::to_text`] wrote; `None` for any other text, or one cut off.
    pub fn from_text(text: &str) -> Option<CountedSeed> {
        let mut seed = CountedSeed::default();
        // The set names go into, and the type made last.
        let mut set: Option<&mut BTreeSet<String>> = None;
        let mut made: Option<String> = None;
        for line in text.lines() {
            let (kind, rest) = line.split_at_checked(1)?;
            match kind {
                " " => {
                    set.as_mut()?.insert(rest.to_string());
                }
                "t" => {
                    seed.types.push(BTreeSet::new());
                    set = seed.types.last_mut();
                }
                "d" => {
                    seed.defs.push(BTreeSet::new());
                    set = seed.defs.last_mut();
                }
                "c" => set = Some(&mut seed.any_call_keys),
                "w" => set = Some(&mut seed.any_write_keys),
                "m" => made = Some(rest.to_string()),
                "C" | "A" | "N" | "U" | "B" | "T" => {
                    let what = match kind {
                        "C" => Made::Class(rest.to_string()),
                        "A" => Made::Array,
                        "N" => Made::Option(Nothing::Null),
                        "U" => Made::Option(Nothing::Undefined),
                        "B" => Made::Option(Nothing::Both),
                        _ => Made::Tuple,
                    };
                    seed.made.insert(made.clone()?, (what, vec![]));
                }
                "p" => (seed.made.get_mut(made.as_ref()?)?.1).push(rest.to_string()),
                "i" => (seed.iface_tables).push((String::new(), rest.parse().ok()?, String::new())),
                "I" => seed.iface_tables.last_mut()?.0 = rest.to_string(),
                "J" => seed.iface_tables.last_mut()?.2 = rest.to_string(),
                "f" => {
                    let mut bits: Vec<bool> = rest.chars().map(|c| c == '1').collect();
                    if bits.len() != FLAG_COUNT + 3 {
                        return None;
                    }
                    seed.no_await_steps = bits.pop()?;
                    seed.collections_run_code = bits.pop()?;
                    seed.any_walked = bits.pop()?;
                    seed.flags = bits;
                    return Some(seed);
                }
                _ => return None,
            }
        }
        None
    }
}
