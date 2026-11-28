//! What `console.log` prints for a `Map`'s or a `Set`'s iterator (std/prelude/map_iterator.velt,
//! set_iterator.velt), as Node prints them: the entries it has left to visit after its tag,
//! `[Map Iterator] { 1, 2 }`, `[Map Entries] { [ 1, 'a' ] }`, `[Set Iterator] { 'x' }`,
//! `[Set Entries] { [ 'x', 'x' ] }`; `[Map Iterator] {  }` when none is left, and
//! `[Object [Map Iterator]]` past the depth limit. The iterator's `[INSPECT]()` gives
//! `{ pairs, items }`: whether it walks entries, and what is left.

use velt_sema::hir::{DefId, TyId, TyKind};

use crate::lower::FnLower;
use crate::vir::{Operand, Place};

impl FnLower<'_, '_> {
    /// `"Map"` or `"Set"` when `m` is the `[INSPECT]()` of std's `MapIterator` or `SetIterator`.
    pub(super) fn std_iterator_inspect(&self, m: DefId) -> Option<&'static str> {
        let owner = self.cx.fn_def(m).self_ty?;
        let TyKind::Adt(d, _) = self.cx.kind(owner) else {
            return None;
        };
        let name = &self.cx.adt_def(d).name;
        if !velt_common::std_modules::is_std(name) {
            return None;
        }
        match name.rsplit("::").next()? {
            "MapIterator" => Some("Map"),
            "SetIterator" => Some("Set"),
            _ => None,
        }
    }

    /// Print `res`, the `{ pairs, items }` (type `rty`) of the iterator of a `kind` (`"Map"`,
    /// `"Set"`), at node's depth `depth`.
    pub(super) fn format_std_iterator(
        &mut self,
        buf: &Operand,
        res: &Place,
        rty: TyId,
        kind: &str,
        depth: &Operand,
    ) {
        let TyKind::Adt(d, _) = self.cx.kind(rty) else {
            crate::lower::ice("an iterator's inspect result that is no object")
        };
        let field = |lw: &Self, name: &str| {
            (lw.cx.adt_def(d).fields.iter().position(|f| f.name == name))
                .unwrap_or_else(|| crate::lower::ice("an iterator's inspect result field"))
                as u32
        };
        let (pairs_at, items_at) = (field(self, "pairs"), field(self, "items"));
        let pairs = self.field_place(res, rty, pairs_at);
        let items = self.field_place(res, rty, items_at);
        let items_ty = self.cx.adt_field_tys(rty)[items_at as usize];
        let TyKind::Array(e) = self.cx.kind(items_ty) else {
            crate::lower::ice("an iterator's inspect items that are no array")
        };
        let (entries_bb, values_bb, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(Operand::Copy(pairs), entries_bb, values_bb);
        for (bb, word) in [(entries_bb, "Entries"), (values_bb, "Iterator")] {
            self.switch_to(bb);
            let tag = format!("[{kind} {word}]");
            self.within_depth(buf, depth, &format!("[Object {tag}]"), None, |lw, child| {
                let start = lw.builder_len(buf);
                lw.push_text(buf, &format!("{tag} "));
                lw.inspect_atom(buf, start);
                let arr = lw.content(&items, items_ty);
                lw.format_braced(buf, &arr, e, &child);
            });
            self.goto(done);
        }
        self.switch_to(done);
    }
}
