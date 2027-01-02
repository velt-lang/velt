//! A whole seed as bytes, for the process that goes on with the program: unlike the text a build leaves
//! for a later start (text.rs), with what is only compared (`Counted::known`, `shapes`, `keeping`) and with
//! names on several lines. The next version is compared with it as with the seed itself.

use std::collections::BTreeSet;
use std::sync::Arc;

use velt_common::chunks::{self, Chunks};
use velt_common::std_hooks::HookSet;
use velt_sema::hir::Nothing;

use super::super::shapes::Shapes;
use super::tables::TableName;
use super::text::{plain_letter, plain_of};
use super::traced::{KeyName, TracedSeed};
use super::{Counted, CountedSeed, Made, ProxySeed};

type Out = Vec<u8>;

fn text(out: &mut Out, s: &str) {
    chunks::put(out, s.as_bytes());
}

fn flag(out: &mut Out, b: bool) {
    out.push(u8::from(b));
}

fn texts<'a>(out: &mut Out, all: impl ExactSizeIterator<Item = &'a String>) {
    chunks::list(out, all, |out, s| text(out, s));
}

fn sets(out: &mut Out, all: &[BTreeSet<String>]) {
    chunks::list(out, all.iter(), |out, s| texts(out, s.iter()));
}

fn flags(out: &mut Out, all: &[bool]) {
    chunks::list(out, all.iter(), |out, b| flag(out, *b));
}

fn read_flag(c: &mut Chunks) -> Option<bool> {
    let (first, rest) = c.0.split_first()?;
    c.0 = rest;
    match first {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn read_set(c: &mut Chunks) -> Option<BTreeSet<String>> {
    Some(c.list(Chunks::text)?.into_iter().collect())
}

/// What a made type is, as a letter and what goes with it.
fn made(out: &mut Out, what: &Made) {
    let (letter, with) = match what {
        Made::Class(name) => ("C", name.as_str()),
        Made::Iface(name) => ("D", name.as_str()),
        Made::Array => ("A", ""),
        Made::Option(Nothing::Null) => ("N", ""),
        Made::Option(Nothing::Undefined) => ("U", ""),
        Made::Option(Nothing::Both) => ("B", ""),
        Made::Tuple => ("T", ""),
        Made::Map => ("M", ""),
        Made::Promise => ("P", ""),
        Made::Result => ("R", ""),
        Made::Shared => ("S", ""),
        Made::Ptr => ("O", ""),
        Made::Fn(true) => ("F", "1"),
        Made::Fn(false) => ("F", "0"),
        Made::Plain(kind) => ("K", plain_letter(kind)),
    };
    text(out, letter);
    text(out, with);
}

fn read_made(c: &mut Chunks) -> Option<Made> {
    let (letter, with) = (c.text()?, c.text()?);
    Some(match letter.as_str() {
        "C" => Made::Class(with),
        "D" => Made::Iface(with),
        "A" => Made::Array,
        "N" => Made::Option(Nothing::Null),
        "U" => Made::Option(Nothing::Undefined),
        "B" => Made::Option(Nothing::Both),
        "T" => Made::Tuple,
        "M" => Made::Map,
        "P" => Made::Promise,
        "R" => Made::Result,
        "S" => Made::Shared,
        "O" => Made::Ptr,
        "F" => Made::Fn(with == "1"),
        "K" => Made::Plain(plain_of(&with)?),
        _ => return None,
    })
}

fn proxies(out: &mut Out, seed: &ProxySeed) {
    let ProxySeed {
        anywhere,
        roots,
        types,
        shapes,
        traced,
        hooks,
    } = seed;
    flag(out, *anywhere);
    [roots, types, traced]
        .iter()
        .for_each(|s| texts(out, s.iter()));
    chunks::list(out, shapes.iter(), |out, names| texts(out, names.iter()));
    chunks::list(out, hooks.words().iter(), |out, w| chunks::number(out, *w));
}

fn read_proxies(c: &mut Chunks) -> Option<ProxySeed> {
    Some(ProxySeed {
        anywhere: read_flag(c)?,
        roots: read_set(c)?,
        types: read_set(c)?,
        traced: read_set(c)?,
        shapes: c.list(|c| c.list(Chunks::text))?.into_iter().collect(),
        hooks: HookSet::from_words(c.list(Chunks::number)?)?,
    })
}

fn traced(out: &mut Out, seed: &TracedSeed) {
    let TracedSeed {
        envs,
        frames,
        weak,
        by_glue,
    } = seed;
    chunks::list(out, envs.iter(), |out, (key, closures)| {
        match key {
            KeyName::Fixed(params, ret, throws, rest) => {
                flag(out, false);
                texts(out, params.iter());
                text(out, ret);
                text(out, throws);
                flag(out, *rest);
            }
            KeyName::Generic(iface) => {
                flag(out, true);
                text(out, iface);
            }
        }
        chunks::list(out, closures.iter(), |out, (name, targs)| {
            text(out, name);
            texts(out, targs.iter());
        });
    });
    chunks::list(out, frames.iter(), |out, (class, holds)| {
        text(out, class);
        texts(out, holds.iter());
    });
    flag(out, *weak);
    flag(out, *by_glue);
}

fn read_traced(c: &mut Chunks) -> Option<TracedSeed> {
    let named = |c: &mut Chunks| Some((c.text()?, c.list(Chunks::text)?));
    Some(TracedSeed {
        envs: c.list(|c| {
            let key = match read_flag(c)? {
                false => KeyName::Fixed(c.list(Chunks::text)?, c.text()?, c.text()?, read_flag(c)?),
                true => KeyName::Generic(c.text()?),
            };
            Some((key, c.list(named)?))
        })?,
        frames: c.list(named)?,
        weak: read_flag(c)?,
        by_glue: read_flag(c)?,
    })
}

impl CountedSeed {
    /// This seed for another process of the same executable ([`CountedSeed::read`]).
    pub fn written(&self) -> Vec<u8> {
        // Every field, so that a new one cannot be forgotten here.
        let Counted {
            types,
            made: all_made,
            defs,
            flags: own_flags,
            any_walked,
            in_cells,
            collections_run_code,
            any_call_keys,
            any_write_keys,
            std_uses,
            proxies: proxied,
            no_await_steps,
            traced: all_traced,
            for_build,
            asks,
            outgrown,
            started,
            borrowed,
            modules,
            iface_tables,
            unseeded_types,
            unseeded_defs,
            unseeded_flags,
            keeping,
            slots,
            sources,
            tagged,
            lists,
            known,
            shapes,
        } = &**self;
        let out = &mut vec![];
        for s in [types, defs, unseeded_types, unseeded_defs] {
            sets(out, s);
        }
        sets(out, in_cells);
        for s in [
            any_call_keys,
            any_write_keys,
            std_uses,
            modules,
            keeping,
            slots,
        ] {
            texts(out, s.iter());
        }
        texts(out, sources.iter());
        texts(out, tagged.iter());
        for f in [own_flags, unseeded_flags, asks] {
            flags(out, f);
        }
        for f in [
            any_walked,
            collections_run_code,
            no_await_steps,
            for_build,
            outgrown,
            &started.0,
            borrowed,
        ] {
            flag(out, *f);
        }
        chunks::list(out, all_made.iter(), |out, (name, what, parts)| {
            text(out, name);
            made(out, what);
            texts(out, parts.iter());
        });
        chunks::list(out, iface_tables.iter(), |out, t| {
            text(out, &t.iface);
            texts(out, t.args.iter());
            text(out, &t.ty);
        });
        chunks::list(out, lists.iter(), |out, (iface, args, method, lists)| {
            text(out, iface);
            texts(out, args.iter());
            text(out, method);
            chunks::list(out, lists.iter(), |out, l| texts(out, l.iter()));
        });
        chunks::list(out, proxied.iter(), proxies);
        chunks::list(out, all_traced.iter(), traced);
        known.write(out);
        chunks::list(out, shapes.0.iter(), |out, (name, all)| {
            text(out, name);
            chunks::list(out, all.iter(), |out, shape| {
                chunks::list(out, shape.iter(), |out, (part, said)| {
                    text(out, part);
                    text(out, said);
                });
            });
        });
        chunks::list(out, shapes.1.iter(), |out, (symbol, modes)| {
            text(out, symbol);
            text(out, modes);
        });
        std::mem::take(out)
    }

    /// The seed [`CountedSeed::written`] wrote; `None` for anything else.
    pub fn read(bytes: &[u8]) -> Option<CountedSeed> {
        let c = &mut Chunks(bytes);
        // (In the order they are written: a struct's fields are read as they stand here.)
        let mut sets = || c.list(read_set);
        let (types, defs) = (sets()?, sets()?);
        let (unseeded_types, unseeded_defs) = (sets()?, sets()?);
        let in_cells = sets()?.try_into().ok()?;
        let seed = Counted {
            types,
            defs,
            unseeded_types,
            unseeded_defs,
            in_cells,
            any_call_keys: read_set(c)?,
            any_write_keys: read_set(c)?,
            std_uses: read_set(c)?,
            modules: read_set(c)?,
            keeping: read_set(c)?,
            slots: read_set(c)?,
            sources: c.list(Chunks::text)?,
            tagged: c.list(Chunks::text)?,
            flags: c.list(read_flag)?,
            unseeded_flags: c.list(read_flag)?,
            asks: c.list(read_flag)?,
            any_walked: read_flag(c)?,
            collections_run_code: read_flag(c)?,
            no_await_steps: read_flag(c)?,
            for_build: read_flag(c)?,
            outgrown: read_flag(c)?,
            started: super::Started(read_flag(c)?),
            borrowed: read_flag(c)?,
            made: c.list(|c| Some((c.text()?, read_made(c)?, c.list(Chunks::text)?)))?,
            iface_tables: {
                let tables = c.list(|c| {
                    let (iface, args) = (c.text()?, c.list(Chunks::text)?);
                    let ty = c.text()?;
                    Some(TableName { iface, args, ty })
                });
                tables?.into_iter().collect()
            },
            lists: c.list(|c| {
                let (iface, args) = (c.text()?, c.list(Chunks::text)?);
                Some((iface, args, c.text()?, c.list(|c| c.list(Chunks::text))?))
            })?,
            proxies: c.list(read_proxies)?.pop(),
            traced: c.list(read_traced)?.pop(),
            known: super::known::Known::read(c)?,
            shapes: {
                let part = |c: &mut Chunks| Some((c.text()?, c.text()?));
                let shapes = c.list(|c| Some((c.text()?, c.list(|c| c.list(part))?)))?;
                let modes =
                    c.list(|c| Some((c.text()?.into_boxed_str(), c.text()?.into_boxed_str())))?;
                Shapes(shapes.into_iter().collect(), modes.into_iter().collect())
            },
        };
        c.0.is_empty().then(|| CountedSeed(Arc::new(seed)))
    }
}
