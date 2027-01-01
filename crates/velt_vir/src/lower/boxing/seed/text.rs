//! A seed as text, which a debug build leaves in the build cache for the program's next one.
//!
//! One name to a line behind a letter that says what it is. A name with a line break in it is left
//! out: a seed may miss names, which the next build then finds again.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::Arc;

use velt_common::std_hooks::HookSet;
use velt_sema::hir::{Nothing, TyKind};

use super::tables::TableName;
use super::traced::{KeyName, TracedSeed};
use super::{Counted, CountedSeed, Made, ProxySeed, FLAG_COUNT};

/// Can `name` stand on a line?
fn one_line(name: &str) -> bool {
    !name.contains(['\n', '\r'])
}

/// The types without parts that lowering may make itself ([`Made::Plain`]), each by a letter.
const PLAIN: [(&str, TyKind); 5] = [
    ("u", TyKind::Unit),
    ("n", TyKind::Never),
    ("e", TyKind::Error),
    ("b", TyKind::Bool),
    ("s", TyKind::Str),
];

pub(super) fn plain_letter(kind: &TyKind) -> &'static str {
    (PLAIN.iter()).find(|(_, k)| k == kind).map_or("", |p| p.0)
}

pub(super) fn plain_of(letter: &str) -> Option<TyKind> {
    (PLAIN.into_iter()).find_map(|(l, k)| (l == letter).then_some(k))
}

impl CountedSeed {
    /// The seed as text ([`CountedSeed::from_text`]): what `Cx::with_seed` reads of it.
    pub fn to_text(&self) -> String {
        // Every field, so that a new one cannot be forgotten here.
        let Counted {
            types,
            made,
            defs,
            flags,
            any_walked,
            in_cells: [in_any_cell, in_cells_only],
            collections_run_code,
            any_call_keys,
            any_write_keys,
            std_uses: _,
            iface_tables,
            proxies,
            no_await_steps,
            unseeded_types,
            unseeded_defs,
            unseeded_flags,
            keeping: _,
            slots: _,
            sources: _,
            tagged: _,
            lists,
            known: _,
            shapes: _,
            traced,
            for_build: _,
            asks,
            outgrown: _,
            started: _,
            borrowed: _,
            modules,
        } = &**self;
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
        set('H', in_any_cell);
        set('L', in_cells_only);
        set('k', modules);
        unseeded_types.iter().for_each(|s| set('u', s));
        unseeded_defs.iter().for_each(|s| set('v', s));
        if let Some(ProxySeed {
            anywhere,
            roots,
            types,
            shapes,
            traced,
            hooks,
        }) = proxies
        {
            set('r', roots);
            set('x', types);
            set('y', traced);
            let plain = |shape: &&Vec<String>| shape.iter().all(|name| one_line(name));
            for shape in shapes.iter().filter(plain) {
                let names = shape.iter().map(|name| format!("Q{name}\n"));
                let _ = write!(out, "s\n{}", names.collect::<String>());
            }
            let words = hooks.words().iter().map(|w| format!(" {w:x}"));
            let _ = writeln!(out, "h{}{}", *anywhere as u8, words.collect::<String>());
        }
        for (name, what, parts) in made {
            let class = match what {
                Made::Class(name) | Made::Iface(name) => name.as_str(),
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
                Made::Iface(iface) => writeln!(out, "m{name}\nD{iface}"),
                Made::Array => writeln!(out, "m{name}\nA"),
                Made::Option(Nothing::Null) => writeln!(out, "m{name}\nN"),
                Made::Option(Nothing::Undefined) => writeln!(out, "m{name}\nU"),
                Made::Option(Nothing::Both) => writeln!(out, "m{name}\nB"),
                Made::Tuple => writeln!(out, "m{name}\nT"),
                Made::Map => writeln!(out, "m{name}\nM"),
                Made::Promise => writeln!(out, "m{name}\nP"),
                Made::Result => writeln!(out, "m{name}\nR"),
                Made::Shared => writeln!(out, "m{name}\nS"),
                Made::Ptr => writeln!(out, "m{name}\nO"),
                Made::Fn(rest) => writeln!(out, "m{name}\nF{}", *rest as u8),
                Made::Plain(kind) => writeln!(out, "m{name}\nK{}", plain_letter(kind)),
            };
            parts.iter().for_each(|p| {
                let _ = writeln!(out, "p{p}");
            });
        }
        for TableName { iface, args, ty } in iface_tables {
            if [iface, ty].into_iter().chain(args).all(|n| one_line(n)) {
                let _ = writeln!(out, "I{iface}\nJ{ty}");
                args.iter().for_each(|a| {
                    let _ = writeln!(out, "i{a}");
                });
            }
        }
        for (iface, args, method, lists) in lists {
            let types = args.iter().chain(lists.iter().flatten());
            if !types.chain([iface, method]).all(|name| one_line(name)) {
                continue;
            }
            let _ = writeln!(out, "X{method}\nV{iface}");
            args.iter().for_each(|t| _ = writeln!(out, "W{t}"));
            for list in lists {
                let _ = writeln!(out, "Y");
                list.iter().for_each(|t| _ = writeln!(out, "Z{t}"));
            }
        }
        if let Some(traced) = traced {
            traced_to_text(traced, &mut out);
        }
        let bits = |bits: &mut dyn Iterator<Item = &bool>| -> String {
            bits.map(|&f| if f { '1' } else { '0' }).collect()
        };
        let _ = writeln!(out, "o{}", bits(&mut asks.iter()));
        let weak_object = unseeded_flags.contains(&true);
        let more = [
            any_walked,
            collections_run_code,
            &weak_object,
            no_await_steps,
        ];
        let _ = writeln!(out, "f{}", bits(&mut flags.iter().chain(more)));
        out
    }

    /// The seed [`CountedSeed::to_text`] wrote; `None` for any other text, or one cut off.
    pub fn from_text(text: &str) -> Option<CountedSeed> {
        let mut seed = Counted::default();
        // The set names go into, and the name of the type that follows.
        let mut set: Option<&mut BTreeSet<String>> = None;
        let mut made: Option<String> = None;
        // The object types that may hold a proxy, by the names of their fields.
        let mut shapes: Vec<Vec<String>> = vec![];
        let mut tables: Vec<TableName> = vec![];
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
                "H" => set = Some(&mut seed.in_cells[0]),
                "L" => set = Some(&mut seed.in_cells[1]),
                "k" => set = Some(&mut seed.modules),
                "u" => {
                    seed.unseeded_types.push(BTreeSet::new());
                    set = seed.unseeded_types.last_mut();
                }
                "v" => {
                    seed.unseeded_defs.push(BTreeSet::new());
                    set = seed.unseeded_defs.last_mut();
                }
                "r" => set = Some(&mut seed.proxies.get_or_insert_default().roots),
                "x" => set = Some(&mut seed.proxies.get_or_insert_default().types),
                "y" => set = Some(&mut seed.proxies.get_or_insert_default().traced),
                "s" => shapes.push(vec![]),
                "Q" => shapes.last_mut()?.push(rest.to_string()),
                "h" => {
                    let (anywhere, words) = rest.split_at_checked(1)?;
                    let words = words.split_whitespace();
                    let words = words.map(|w| u64::from_str_radix(w, 16).ok());
                    let hooks = HookSet::from_words(words.collect::<Option<Vec<u64>>>()?)?;
                    set = None;
                    let proxies = seed.proxies.get_or_insert_default();
                    (proxies.hooks, proxies.anywhere) = (hooks, anywhere == "1");
                    proxies.shapes = shapes.drain(..).collect();
                }
                "m" => made = Some(rest.to_string()),
                "C" | "D" | "A" | "N" | "U" | "B" | "T" | "M" | "P" | "R" | "S" | "O" | "F"
                | "K" => {
                    let what = match kind {
                        "C" => Made::Class(rest.to_string()),
                        "D" => Made::Iface(rest.to_string()),
                        "A" => Made::Array,
                        "N" => Made::Option(Nothing::Null),
                        "U" => Made::Option(Nothing::Undefined),
                        "B" => Made::Option(Nothing::Both),
                        "M" => Made::Map,
                        "P" => Made::Promise,
                        "R" => Made::Result,
                        "S" => Made::Shared,
                        "O" => Made::Ptr,
                        "F" => Made::Fn(rest == "1"),
                        "K" => Made::Plain(plain_of(rest)?),
                        _ => Made::Tuple,
                    };
                    seed.made.push((made.take()?, what, vec![]));
                }
                "p" => seed.made.last_mut()?.2.push(rest.to_string()),
                "I" => tables.push(TableName {
                    iface: rest.to_string(),
                    ..Default::default()
                }),
                "J" => tables.last_mut()?.ty = rest.to_string(),
                "i" => tables.last_mut()?.args.push(rest.to_string()),
                "X" => (seed.lists).push((String::new(), vec![], rest.to_string(), vec![])),
                "V" => seed.lists.last_mut()?.0 = rest.to_string(),
                "W" => seed.lists.last_mut()?.1.push(rest.to_string()),
                "Y" => seed.lists.last_mut()?.3.push(vec![]),
                "Z" => (seed.lists.last_mut()?.3.last_mut()?).push(rest.to_string()),
                "E" | "G" | "a" | "b" | "l" | "n" | "q" | "g" | "j" | "z" => {
                    traced_line(seed.traced.get_or_insert_default(), kind, rest)?;
                }
                "o" => seed.asks = rest.chars().map(|c| c == '1').collect(),
                "f" => {
                    let mut bits: Vec<bool> = rest.chars().map(|c| c == '1').collect();
                    if bits.len() != FLAG_COUNT + 4 {
                        return None;
                    }
                    seed.no_await_steps = bits.pop()?;
                    seed.unseeded_flags = vec![bits.pop()?];
                    seed.collections_run_code = bits.pop()?;
                    seed.any_walked = bits.pop()?;
                    seed.flags = bits;
                    seed.iface_tables = tables.into_iter().collect();
                    seed.for_build = true;
                    return Some(CountedSeed(Arc::new(seed)));
                }
                _ => return None,
            }
        }
        None
    }
}

/// One name to a line, as the rest of the seed. A line `z` first: there may be nothing to trace.
fn traced_to_text(seed: &TracedSeed, out: &mut String) {
    let mut line = |kind: char, name: &str| {
        // One that can't stand on a line makes its closure or type unknown, not another.
        let _ = writeln!(out, "{kind}{}", if one_line(name) { name } else { "" });
    };
    let [weak, by_glue] = [seed.weak, seed.by_glue].map(u8::from);
    line('z', &format!("{weak}{by_glue}"));
    for (key, closures) in &seed.envs {
        match key {
            KeyName::Fixed(params, ret, throws, rest) => {
                line('E', if *rest { "1" } else { "0" });
                params.iter().for_each(|p| line('a', p));
                line('b', ret);
                line('l', throws);
            }
            KeyName::Generic(iface) => line('G', iface),
        }
        for (def, targs) in closures {
            line('n', def);
            targs.iter().for_each(|t| line('q', t));
        }
    }
    for (class, holds) in &seed.frames {
        line('g', class);
        holds.iter().for_each(|t| line('j', t));
    }
}

/// Reads a line of [`traced_to_text`]; `None` where it can't stand.
fn traced_line(seed: &mut TracedSeed, kind: &str, rest: &str) -> Option<()> {
    let name = rest.to_string();
    let TracedSeed {
        envs,
        frames,
        weak,
        by_glue,
    } = seed;
    match kind {
        "z" => (*weak, *by_glue) = (rest.starts_with('1'), rest.ends_with('1')),
        "E" => {
            let key = KeyName::Fixed(vec![], String::new(), String::new(), rest == "1");
            envs.push((key, vec![]));
        }
        "G" => envs.push((KeyName::Generic(name), vec![])),
        "a" | "b" | "l" => {
            let KeyName::Fixed(params, ret, throws, _) = &mut envs.last_mut()?.0 else {
                return None;
            };
            match kind {
                "a" => params.push(name),
                "b" => *ret = name,
                _ => *throws = name,
            }
        }
        "n" => envs.last_mut()?.1.push((name, vec![])),
        "q" => (envs.last_mut()?.1.last_mut()?.1).push(name),
        "g" => frames.push((name, vec![])),
        "j" => frames.last_mut()?.1.push(name),
        _ => return None,
    }
    Some(())
}
