//! The statics a program has one of, by what each is: code names them by number, and another
//! context's or build's number means the one of the same kind and key here.

use rustc_hash::FxHashMap;
use velt_sema::hir::{DefId, TyId};

use super::Unsay as _;
use crate::lower::record::{Said, Say as _};
use crate::lower::Cx;
use crate::vir::StaticId;

impl Cx<'_> {
    /// The statics there is one of in a program, by what each is: its kind and key.
    pub(super) fn static_keys(&self) -> FxHashMap<StaticId, (&'static str, Said)> {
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
                let name = match std::str::from_utf8(bytes).unwrap_or_default() {
                    env if env.ends_with("unbound\0") => "unbound env",
                    name => name,
                };
                let known = [
                    "undefined box",
                    "null box",
                    "undefined array",
                    "unbound env",
                ];
                let known = known.contains(&name);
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
            "string" => {
                let text = String::unsay(key)?;
                // Where a place is now is the code's to say (`velt_codegen_cl::CodePosition`).
                if text.starts_with(crate::lower::static_objects::POSITION) {
                    return None;
                }
                self.static_str_object(&text)
            }
            "shape" => self.shape_static(<Vec<String>>::unsay(key)?),
            "atomic" => {
                crate::lower::FnLower::bare(self, vec![]).static_atomic_data(DefId::unsay(key)?)?
            }
            "display" => self.class_display(DefId::unsay(key)?),
            "empty display" => self.empty_display(),
            "module" => self.module_desc(),
            "made once" => match String::unsay(key)?.as_str() {
                "undefined array" => self.undefined_array_word(),
                "undefined box" => self.undefined_box(),
                "null box" => self.null_box(),
                "unbound env" => self.unbound_env(),
                _ => return None,
            },
            _ => return None,
        })
    }
}
