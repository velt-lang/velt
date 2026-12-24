//! What only code names (code.rs), as rows of a book: statics, externs and debug types. A static the
//! program has one of is known by what it is, any other by its bytes.

use rustc_hash::FxHashMap;
use velt_sema::hir::{DefId, TyId};

use super::read::Reader;
use super::rows::{scalar, tag, Sink};
use super::unsay::{Unsay as _, SCALARS};
use crate::lower::record::{Said, Say as _};
use crate::lower::Cx;
use crate::vir::{Const, DebugTyId, ExternId, StaticData, StaticId, Ty};

impl Cx<'_> {
    /// The statics there is one of in a program, by what each is: its kind and key.
    fn static_keys(&self) -> FxHashMap<StaticId, (&'static str, Said)> {
        let mut out = FxHashMap::default();
        for (key, id) in &self.lay.vtables {
            out.insert(*id, ("table", key.say()));
        }
        for (key, id) in &self.lay.gen_tables {
            out.insert(*id, ("generator", key.say()));
        }
        for (t, id) in &self.cycle_descs {
            out.insert(*id, ("cycle_desc", t.say()));
        }
        for (s, id) in &self.str_objects {
            out.insert(*id, ("string", s.say()));
        }
        for (keys, id) in &self.shapes_made {
            out.insert(*id, ("shape", keys.say()));
        }
        // Its entries are in the order the shared body of the program asked for them.
        for (_, id) in self.all_dicts() {
            out.insert(id, ("dictionary", Said::Unsaid));
        }
        for (d, id) in &self.lay.class_displays {
            out.insert(*id, ("display", d.say()));
        }
        // Its entries are the type arguments the program calls it with.
        for id in self.lay.slot_tables.values() {
            out.insert(*id, ("slot", Said::Unsaid));
        }
        for (d, id) in &self.static_atomics {
            if let Some(id) = id {
                out.insert(*id, ("atomic", d.say()));
            }
        }
        // Compared by its address.
        for id in self.symbol_records.by_id.values() {
            out.insert(*id, ("symbol", Said::Unsaid));
        }
        let one = [
            ("empty display", self.lay.empty_display),
            ("module", self.module_desc),
        ];
        // Of the whole program.
        let whole = [self.symbol_records.table, self.statics_table];
        for id in whole.into_iter().flatten() {
            out.insert(id, ("whole", Said::Unsaid));
        }
        for (kind, id) in one {
            if let Some(id) = id {
                out.insert(id, (kind, ().say()));
            }
        }
        // Without an alignment: one made for its address.
        for ((bytes, align), id) in &self.static_map {
            if *align == 0 {
                let name = std::str::from_utf8(bytes).unwrap_or_default();
                let known = ["undefined box", "null box", "undefined array"].contains(&name);
                let key = if known { name.say() } else { Said::Unsaid };
                out.insert(*id, ("made once", key));
            }
        }
        out
    }

    /// The static of `kind` and `key` ([`Self::static_keys`]); `None` for one that code of
    /// another program can't name.
    pub(super) fn static_of(&mut self, kind: &str, key: &Said) -> Option<StaticId> {
        Some(match kind {
            "table" => self.vtable(crate::lower::VtableKey::unsay(key)?),
            "generator" => {
                let (def, targs) = <(DefId, Vec<TyId>)>::unsay(key)?;
                let info = self.async_info(def, &targs)?;
                self.gen_table(def, &targs, &info)
            }
            "cycle_desc" => self.cycle_desc(TyId::unsay(key)?),
            "string" => self.static_str_object(&String::unsay(key)?),
            "shape" => self.shape_static(<Vec<String>>::unsay(key)?),
            "display" => self.class_display(DefId::unsay(key)?),
            "atomic" => {
                crate::lower::FnLower::bare(self, vec![]).static_atomic_id(DefId::unsay(key)?)?
            }
            "empty display" => self.empty_display(),
            "module" => self.module_desc(),
            "made once" => match String::unsay(key)?.as_str() {
                "undefined array" => self.undefined_array_word(),
                "undefined box" => self.undefined_box(),
                "null box" => self.null_box(),
                _ => return None,
            },
            _ => return None,
        })
    }

    fn debug_keys(&self) -> FxHashMap<DebugTyId, TyId> {
        self.debug.as_ref().map(|d| d.keys()).unwrap_or_default()
    }

    pub(super) fn static_row<S: Sink>(&mut self, id: StaticId, w: &mut S) -> Option<Vec<S::Word>> {
        let n = S::Word::from;
        let keys = (w.seen().statics).get_or_insert_with(|| self.static_keys());
        if let Some((kind, key)) = keys.get(&id).cloned() {
            let row = vec![n(tag::STATIC), w.text(kind), self.write_said(&key, w)?];
            return Some(row);
        }
        let s = self.statics[id.0 as usize].clone();
        // One the program has one of is named above, or its functions aren't kept.
        if !s.address_free || s.mutable.is_some() || s.symbol.is_some() || s.c_global {
            return None;
        }
        let len = s.bytes.len() as u32;
        let mut row = vec![n(tag::DATA), n(s.align), n(s.address_free.into()), n(len)];
        for b in s.bytes.chunks(4) {
            row.push(n(b.iter().rev().fold(0, |w, b| w << 8 | u32::from(*b))));
        }
        for (at, c) in s.relocs {
            let to = match c {
                Const::Static(s) => Said::Static(s),
                Const::Func(f) => Said::Func(f),
                Const::Extern(e) => Said::Extern(e),
                _ => return None,
            };
            row.extend([n(at), self.write_said(&to, w)?]);
        }
        Some(row)
    }

    pub(super) fn extern_row<S: Sink>(&mut self, id: ExternId, w: &mut S) -> Option<Vec<S::Word>> {
        let n = S::Word::from;
        let e = self.externs[id.0 as usize].clone();
        // One of the JavaScript host, or passing C structs by value, is made where it is
        // called.
        let plain = e.host.is_none() && e.c_abi.is_none();
        if !plain || self.extern_map.get(&e.symbol) != Some(&id) {
            return None;
        }
        let flags =
            u32::from(e.noreturn) | u32::from(e.variadic) << 1 | u32::from(e.c_decl.is_some()) << 2;
        let decl = w.text(e.c_decl.as_deref().unwrap_or_default());
        let mut row = vec![n(tag::EXTERN), w.text(&e.symbol), n(flags), decl];
        for t in [e.ret].into_iter().chain(e.params) {
            // One more than its number: none is `Unit`.
            row.push(n(match t {
                Ty::Unit => 0,
                t => scalar(t)? + 1,
            }));
        }
        Some(row)
    }

    pub(super) fn debug_row<S: Sink>(&mut self, id: DebugTyId, w: &mut S) -> Option<Vec<S::Word>> {
        let n = S::Word::from;
        let types = w.seen().debug.get_or_insert_with(|| self.debug_keys());
        let t = *types.get(&id)?;
        Some(vec![n(tag::DEBUG), self.write_ty(t, w)?])
    }
}

impl Reader {
    /// The row `row` of one of these.
    pub(super) fn read_code(&mut self, cx: &mut Cx, row: &[u32]) -> Option<Said> {
        let book = self.book.clone();
        let text = |i: u32| book.text(i);
        match row {
            [tag::DATA, align, free, len, rest @ ..] => {
                let (words, relocs) = rest.split_at_checked((*len as usize).div_ceil(4))?;
                let mut bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
                bytes.truncate(*len as usize);
                let mut to = vec![];
                for r in relocs.as_chunks::<2>().0 {
                    to.push((
                        r[0],
                        match self.said(cx, r[1])? {
                            Said::Static(s) => Const::Static(s),
                            Said::Func(f) => Const::Func(f),
                            Said::Extern(e) => Const::Extern(e),
                            _ => return None,
                        },
                    ));
                }
                if *free == 0 {
                    return None;
                }
                let id = match to.is_empty() {
                    true => cx.static_bytes(bytes, *align),
                    false => {
                        cx.statics.push(StaticData {
                            bytes,
                            align: *align,
                            relocs: to,
                            address_free: true,
                            ..Default::default()
                        });
                        StaticId(cx.statics.len() as u32 - 1)
                    }
                };
                Some(Said::Static(id))
            }
            [tag::STATIC, kind, key] => {
                let key = self.said(cx, *key)?;
                let id = cx.static_of(text(*kind)?, &key)?;
                Some(Said::Static(id))
            }
            [tag::EXTERN, symbol, flags, decl, ret, params @ ..] => {
                let ty = |n: &u32| match n.checked_sub(1) {
                    None => Some(Ty::Unit),
                    Some(n) => SCALARS.get(n as usize).copied(),
                };
                let params = params.iter().map(ty).collect::<Option<_>>()?;
                let (symbol, ret) = (text(*symbol)?, ty(ret)?);
                let id = match flags >> 1 {
                    0 => cx.extern_sym(symbol, params, ret, flags & 1 != 0),
                    _ => {
                        let id = cx.extern_sym_c(symbol, params, ret, flags & 2 != 0, None);
                        if flags & 4 != 0 {
                            cx.externs[id.0 as usize].c_decl = Some(text(*decl)?.to_string());
                        }
                        id
                    }
                };
                Some(Said::Extern(id))
            }
            [tag::DEBUG, t] => {
                let t = self.ty(cx, *t)?;
                cx.debug.as_ref()?;
                Some(Said::Debug(cx.debug_ty(t)))
            }
            _ => None,
        }
    }
}
