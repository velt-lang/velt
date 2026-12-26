//! The file of [`StdKnown`]: fixed-size records read at their offsets, so a check that opens it
//! decodes only what it asks for.
//!
//! ```text
//! magic (8)  key (32)  CRC-32 of what follows (4)
//! counts: modules, functions, sets, members, names, text bytes, imports (4 each)
//! modules    path (name), content hash (32), first and end function, the modules its functions
//!            run code of beyond its imports (set), first and end import; sorted by path
//! functions  position, tag, throws (set), classes (set), modes (name), flags; by module, then
//!            position and tag
//! sets       first and end member
//! members    name
//! names      start and end in the text
//! text       UTF-8
//! imports    module, `NOT_KNOWN` for one that is none of these
//! ```
//!
//! Numbers are little-endian. A file that is short, damaged, of another format or of another key
//! is no table ([`StdKnown::open`]), and every read inside one is checked, so whatever the file
//! holds costs a check its speed and nothing else.

use rustc_hash::{FxHashMap, FxHashSet};

const MAGIC: &[u8; 8] = b"VELTKNW5";
const HEAD: usize = 8 + 32 + 4;
const COUNTS: usize = 7 * 4;
const MODULE: usize = 4 + 32 + 4 + 4 + 4 + 4 + 4;
const FUNCTION: usize = 4 + 4 + 2 + 2 + 2 + 2;
const RANGE: usize = 4 + 4;
const MEMBER: usize = 4;
const IMPORT: usize = 4;
const NOT_KNOWN: u32 = u32::MAX;

/// The errors of the function are what they are in every program ([`super::make`]).
pub(super) const CLOSED: u16 = 1;
/// A check needn't look at the function's body either.
pub(super) const SKIPS: u16 = 2;
/// [`CLOSED`] and [`SKIPS`] when the check knows the modules beyond the imports of the function's
/// module as well ([`StdKnown::beyond`]).
pub(super) const CLOSED_BEYOND: u16 = 8;
pub(super) const SKIPS_BEYOND: u16 = 16;
/// The function's result, or what its constructor makes, is a new value: nothing else has it
/// (`fresh_returns`).
pub(super) const NEW: u16 = 32;
/// The method keeps its `this` to itself (`fresh_returns::keeps_this`).
pub(super) const KEEPS_THIS: u16 = 64;
/// The function takes only texts, numbers and booleans, and nothing it runs has a value whose type
/// says too little of it, or is a generator (`super::make`, `Seen::wide`): a program with a
/// `Proxy`, accessors in its objects or objects without a prototype can't change what it is,
/// whatever it hands std elsewhere, nor can one that calls a generator's `throw`.
pub(super) const PLAIN: u16 = 128;
/// The record is of an interface's slot: `tag` is the slot, `position` the interface's.
pub(super) const SLOT: u16 = 4;

/// What std's functions throw, how they take their parameters, and whose bodies a check needn't
/// look at, as a check of all of std found it (module docs of [`super`]).
pub struct StdKnown {
    bytes: Vec<u8>,
    counts: [usize; 7],
    /// Where each part starts: modules, functions, sets, members, names, text, imports.
    parts: [usize; 7],
    /// The check compares the modules of [`Self::beyond`] too.
    knows_beyond: bool,
}

/// One function (or slot) of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Record {
    pub position: u32,
    pub tag: u32,
    pub throws: u16,
    pub classes: u16,
    pub modes: u16,
    pub flags: u16,
}

impl StdKnown {
    /// The table in `bytes`, when it is whole and was written under `key`.
    pub fn open(bytes: Vec<u8>, key: &[u8; 32]) -> Option<StdKnown> {
        let head = bytes.get(..HEAD)?;
        if &head[..8] != MAGIC || &head[8..40] != key {
            return None;
        }
        let rest = &bytes[HEAD..];
        if crc32fast::hash(rest).to_le_bytes() != head[40..44] {
            return None;
        }
        let mut counts = [0; 7];
        for (i, n) in counts.iter_mut().enumerate() {
            *n = u32_at(&bytes, HEAD + i * 4)? as usize;
        }
        let sizes = [MODULE, FUNCTION, RANGE, MEMBER, RANGE, 1, IMPORT];
        let (mut parts, mut at) = ([0; 7], HEAD + COUNTS);
        for i in 0..7 {
            parts[i] = at;
            at = at.checked_add(counts[i].checked_mul(sizes[i])?)?;
        }
        (at == bytes.len()).then_some(StdKnown {
            bytes,
            counts,
            parts,
            knows_beyond: false,
        })
    }

    /// The table for a check that compares the contents of the modules of [`Self::beyond`] too, for
    /// each module it has: it answers for more functions.
    pub fn knowing_beyond(self) -> StdKnown {
        StdKnown {
            knows_beyond: true,
            ..self
        }
    }

    /// Whether the check compares the modules of [`Self::beyond`] too ([`Self::knowing_beyond`]).
    pub fn knows_beyond(&self) -> bool {
        self.knows_beyond
    }

    /// The content hash of the source the table knows module `path` by; `None` for a module it
    /// lacks.
    pub fn module_hash(&self, path: &str) -> Option<&[u8; 32]> {
        let at = self.parts[0] + self.module(path)? * MODULE + 4;
        self.bytes.get(at..at + 32)?.try_into().ok()
    }

    /// The modules that what the table knows of the functions of modules `paths` rests on besides
    /// those that their imports and the prelude's lead to, for a check that compares them too
    /// ([`Self::knowing_beyond`]) by [`Self::module_hash`]; `None` when it can't tell.
    pub fn beyond<'a>(&self, paths: impl Iterator<Item = &'a str>) -> Option<Vec<&str>> {
        // Many modules share a set, and the sets most of their names.
        let mut sets: Vec<u32> = paths
            .filter_map(|p| self.module(p))
            .map(|m| u32_at(&self.bytes, self.parts[0] + m * MODULE + 44))
            .collect::<Option<_>>()?;
        sets.sort_unstable();
        sets.dedup();
        let mut names = vec![];
        for set in sets {
            names.extend(self.members(u16::try_from(set).ok()?)?);
        }
        names.sort_unstable();
        names.dedup();
        names.into_iter().map(|n| self.name(n)).collect()
    }

    /// How many modules and functions it has.
    pub fn len(&self) -> (usize, usize) {
        (self.counts[0], self.counts[1])
    }

    /// Module `path` and every module its imports lead to; `None` when the table lacks one.
    pub fn reached(&self, path: &str) -> Option<Vec<&str>> {
        let (mut todo, mut seen) = (vec![self.module(path)?], FxHashSet::default());
        let mut out = vec![];
        while let Some(m) = todo.pop() {
            if m >= self.counts[0] || !seen.insert(m) {
                continue;
            }
            let at = self.parts[0] + m * MODULE;
            out.push(self.name(u32_at(&self.bytes, at)?)?);
            let (from, to) = (u32_at(&self.bytes, at + 48)?, u32_at(&self.bytes, at + 52)?);
            if to as usize > self.counts[6] {
                return None;
            }
            for i in from..to {
                match u32_at(&self.bytes, self.parts[6] + i as usize * IMPORT)? {
                    NOT_KNOWN => return None,
                    m => todo.push(m as usize),
                }
            }
        }
        Some(out)
    }

    fn module(&self, path: &str) -> Option<usize> {
        let (mut lo, mut hi) = (0, self.counts[0]);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let name = self.name(u32_at(&self.bytes, self.parts[0] + mid * MODULE)?)?;
            match name.cmp(path) {
                std::cmp::Ordering::Equal => return Some(mid),
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    }

    /// The functions of module `path`, as indices for [`Self::find`].
    pub(super) fn functions(&self, path: &str) -> std::ops::Range<usize> {
        let range = || {
            let at = self.parts[0] + self.module(path)? * MODULE + 36;
            let (from, to) = (u32_at(&self.bytes, at)?, u32_at(&self.bytes, at + 4)?);
            (from <= to && to as usize <= self.counts[1]).then_some(from as usize..to as usize)
        };
        range().unwrap_or(0..0)
    }

    fn record(&self, i: usize) -> Option<Record> {
        let at = self.parts[1].checked_add(i.checked_mul(FUNCTION)?)?;
        let b = self.bytes.get(at..at + FUNCTION)?;
        let short = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        Some(Record {
            position: u32_at(b, 0)?,
            tag: u32_at(b, 4)?,
            throws: short(8),
            classes: short(10),
            modes: short(12),
            flags: short(14),
        })
    }

    /// The record at `position` with `tag` among `functions` (of one module).
    pub(super) fn find(
        &self,
        functions: &std::ops::Range<usize>,
        position: u32,
        tag: u32,
        slot: bool,
    ) -> Option<Record> {
        let (mut lo, mut hi) = (functions.start, functions.end);
        let want = (position, slot, tag);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let r = self.record(mid)?;
            match (r.position, r.flags & SLOT != 0, r.tag).cmp(&want) {
                std::cmp::Ordering::Equal => return Some(r),
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    }

    /// The names in set `id`.
    pub(super) fn set(&self, id: u16) -> Option<Vec<&str>> {
        let members = self.members(id)?;
        members.into_iter().map(|n| self.name(n)).collect()
    }

    /// The names in set `id`, by number.
    fn members(&self, id: u16) -> Option<Vec<u32>> {
        let at = self.parts[2] + usize::from(id) * RANGE;
        if usize::from(id) >= self.counts[2] {
            return None;
        }
        let (from, to) = (u32_at(&self.bytes, at)?, u32_at(&self.bytes, at + 4)?);
        if to as usize > self.counts[3] {
            return None;
        }
        (from..to)
            .map(|i| u32_at(&self.bytes, self.parts[3] + i as usize * MEMBER))
            .collect()
    }

    /// Name `id`.
    pub(super) fn name(&self, id: u32) -> Option<&str> {
        let id = id as usize;
        if id >= self.counts[4] {
            return None;
        }
        let at = self.parts[4] + id * RANGE;
        let (from, to) = (u32_at(&self.bytes, at)?, u32_at(&self.bytes, at + 4)?);
        let text = &self.bytes[self.parts[5]..self.parts[6]];
        std::str::from_utf8(text.get(from as usize..to as usize)?).ok()
    }
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// What a check of all of std found, before it is a file ([`Made::encode`]).
#[derive(Default)]
pub struct Made {
    /// Per std module: its path, its file, its functions, and the modules those run code of beyond
    /// its imports ([`StdKnown::beyond`]).
    pub(super) modules: Vec<(String, velt_common::FileId, Vec<Record>, Vec<String>)>,
    /// Per std module, by path: the paths of the modules it imports.
    pub(super) imports: FxHashMap<String, Vec<String>>,
    pub(super) names: Interned<String>,
    pub(super) sets: Interned<Vec<u32>>,
}

/// Values by the order they were first seen in.
pub(super) struct Interned<T> {
    ids: FxHashMap<T, u32>,
    list: Vec<T>,
}

impl<T> Default for Interned<T> {
    fn default() -> Self {
        Interned {
            ids: FxHashMap::default(),
            list: vec![],
        }
    }
}

impl<T: Clone + Eq + std::hash::Hash> Interned<T> {
    pub(super) fn id(&mut self, value: T) -> u32 {
        if let Some(&id) = self.ids.get(&value) {
            return id;
        }
        let id = self.list.len() as u32;
        self.list.push(value.clone());
        self.ids.insert(value, id);
        id
    }
}

impl Made {
    /// The names of set `id`.
    pub(super) fn names_of(&self, id: u16) -> Vec<String> {
        let ids = self.sets.list.get(id as usize).into_iter().flatten();
        ids.filter_map(|&n| self.names.list.get(n as usize).cloned())
            .collect()
    }

    /// The set of `names`, whatever their order; `None` when there are more sets than a record
    /// can name.
    pub(super) fn set(&mut self, mut names: Vec<String>) -> Option<u16> {
        names.sort();
        names.dedup();
        let ids = names.into_iter().map(|n| self.names.id(n)).collect();
        u16::try_from(self.sets.id(ids)).ok()
    }

    /// The file of this table under `key`; `hash` gives the content hash of a module's file, and
    /// a module without one is left out.
    pub fn encode(
        mut self,
        key: &[u8; 32],
        hash: impl Fn(velt_common::FileId) -> Option<[u8; 32]>,
    ) -> Vec<u8> {
        let mut modules = std::mem::take(&mut self.modules);
        modules.sort_by(|a, b| a.0.cmp(&b.0));
        // Two modules of one path: neither is known by it.
        let twice: Vec<String> = (modules.windows(2))
            .filter(|w| w[0].0 == w[1].0)
            .map(|w| w[0].0.clone())
            .collect();
        modules.retain(|m| !twice.contains(&m.0));
        let modules: Vec<_> = (modules.into_iter())
            .filter_map(|(path, file, records, beyond)| {
                Some((path, hash(file)?, records, self.set(beyond)?))
            })
            .collect();
        let at: FxHashMap<String, u32> = (modules.iter().zip(0..))
            .map(|(m, i)| (m.0.clone(), i))
            .collect();
        let (mut head, mut functions, mut imports) = (vec![], vec![], vec![]);
        let (n_modules, mut n_functions, mut n_imports) = (modules.len() as u32, 0u32, 0u32);
        for (path, hash, mut records, beyond) in modules {
            let mut to: Vec<u32> = (self.imports.get(&path).into_iter().flatten())
                .map(|p| at.get(p).copied().unwrap_or(NOT_KNOWN))
                .collect();
            to.sort_unstable();
            to.dedup();
            let place = |r: &Record| (r.position, r.flags & SLOT != 0, r.tag);
            records.sort_by_key(place);
            // Two functions a check can't tell apart: it knows neither.
            let twice: Vec<_> = (records.windows(2))
                .filter(|w| place(&w[0]) == place(&w[1]))
                .map(|w| place(&w[0]))
                .collect();
            records.retain(|r| !twice.contains(&place(r)));
            put(&mut head, self.names.id(path));
            head.extend_from_slice(&hash);
            put(&mut head, n_functions);
            n_functions += records.len() as u32;
            put(&mut head, n_functions);
            put(&mut head, u32::from(beyond));
            put(&mut head, n_imports);
            n_imports += to.len() as u32;
            put(&mut head, n_imports);
            for m in to {
                put(&mut imports, m);
            }
            for r in records {
                put(&mut functions, r.position);
                put(&mut functions, r.tag);
                for n in [r.throws, r.classes, r.modes, r.flags] {
                    functions.extend_from_slice(&n.to_le_bytes());
                }
            }
        }
        let (mut sets, mut members, mut names, mut text) = (vec![], vec![], vec![], vec![]);
        let mut n_members = 0u32;
        for set in &self.sets.list {
            put(&mut sets, n_members);
            n_members += set.len() as u32;
            put(&mut sets, n_members);
            for &name in set {
                put(&mut members, name);
            }
        }
        for name in &self.names.list {
            put(&mut names, text.len() as u32);
            text.extend_from_slice(name.as_bytes());
            put(&mut names, text.len() as u32);
        }
        let mut rest = vec![];
        for n in [
            n_modules,
            n_functions,
            self.sets.list.len() as u32,
            n_members,
            self.names.list.len() as u32,
            text.len() as u32,
            n_imports,
        ] {
            put(&mut rest, n);
        }
        for part in [head, functions, sets, members, names, text, imports] {
            rest.extend_from_slice(&part);
        }
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(key);
        put(&mut out, crc32fast::hash(&rest));
        out.extend_from_slice(&rest);
        out
    }
}

fn put(out: &mut Vec<u8>, n: u32) {
    out.extend_from_slice(&n.to_le_bytes());
}
