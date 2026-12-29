//! Sema's object types and unions by their canonical members. Its tables name the members' types
//! as sema has them, and a function type in them may say "throws" where none of its values does:
//! lowering's canonical type says so, and would not find the shape.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::expansive_types::mentions_one;
use velt_sema::hir::{AdtKind, Def, DefId, TyId, TyKind};

use crate::lower::Cx;

/// How often the shapes are named again: a member may itself be such a shape.
const ROUNDS: usize = 4;

type Fields = Vec<(String, TyId, bool, bool)>;

/// The definitions of the shapes whose members' canonical types aren't sema's.
///
/// They are found when a type's members are first no shape of sema's: a type made canonical before
/// that has only such members and doesn't depend on them. Most small programs never have another,
/// and the tables have every shape of std in a check by its unit.
#[derive(Default)]
pub(in crate::lower) struct AnsweredShapes {
    named: Named,
    state: State,
}

#[derive(Default, Clone, Copy, PartialEq, Debug)]
enum State {
    /// Nothing asks for them: before the pass knows what they depend on, and while they are found.
    #[default]
    Closed,
    /// To be found by the first that asks.
    Unasked,
    Found,
}

#[derive(Default, PartialEq)]
struct Named {
    objects: FxHashMap<Fields, DefId>,
    unions: FxHashMap<Vec<TyId>, DefId>,
}

impl Cx<'_> {
    /// [`AnsweredShapes`], found on first use. A shape with a type that never ends (velt_sema
    /// `expansive_types.rs`) is left out: nothing uses it, and it has no canonical type to come to.
    fn answered_shapes(&mut self) -> &Named {
        if self.answered_shapes.state == State::Unasked {
            self.answered_shapes.state = State::Closed;
            let endless = self.lay.endless.clone().unwrap_or_default();
            // The tables are no function's, whichever one asked.
            let of = (self.cur_def.take(), std::mem::take(&mut self.map_fields));
            let known = std::mem::take(&mut self.anon.memo);
            self.find_answered_shapes(&endless);
            // The type that asks may be a part of others that are being made canonical, which are
            // themselves until then (`Cx::canon_union`).
            self.anon.memo.insert_all(known);
            (self.cur_def, self.map_fields) = of;
            self.answered_shapes.state = State::Found;
        }
        &self.answered_shapes.named
    }

    /// From here on a type may ask for [`AnsweredShapes`]: all they depend on is known. They are
    /// found at once in a program with a generic object type that reaches itself: of two instances
    /// of one shape the first seen stands for both (`Cx::recursive_shape`), which is the first of
    /// the tables, not of the functions being lowered.
    pub(in crate::lower) fn open_answered_shapes(&mut self) {
        self.answered_shapes.state = State::Unasked;
        let instance = |cx: &Self, i: usize| match cx.raw_kind(TyId(i as u32)) {
            TyKind::Adt(d, args) if !args.is_empty() => match cx.hir.def(*d) {
                Def::Adt(a) if a.kind == AdtKind::Anon => Some(*d),
                _ => None,
            },
            _ => None,
        };
        for i in 0..self.types.len() {
            if instance(self, i).is_some_and(|d| self.reaches_itself(d)) {
                self.answered_shapes();
                return;
            }
        }
    }

    fn find_answered_shapes(&mut self, endless: &FxHashSet<DefId>) {
        let (hir, o) = (self.hir, crate::lower::record::between());
        let ends = |cx: &Self, t: TyId| endless.is_empty() || !mentions_one(&cx.types, t, endless);
        // (The types made canonical here are numbered as they come: in one order.)
        let mut objects: Vec<_> = hir.anon_shapes().all(o).collect();
        objects.sort_unstable_by_key(|(_, d)| d.0);
        let mut unions: Vec<_> = hir.union_shapes().all(o).collect();
        unions.sort_unstable_by_key(|(_, d)| d.0);
        let mark = self.unreduced.len();
        for _ in 0..ROUNDS {
            let mut found = Named::default();
            // Of two definitions of one shape the first stands for both, whatever the order here.
            let first = |at: &mut DefId, d: DefId| *at = (*at).min(d);
            for (key, &d) in &objects {
                if !key.iter().all(|f| ends(self, f.1)) {
                    continue;
                }
                let of = |cx: &mut Self, f: &(String, TyId, bool, bool)| {
                    (f.0.clone(), cx.canon(f.1), f.2, f.3)
                };
                let own: Fields = key.iter().map(|f| of(self, f)).collect();
                if own != **key {
                    first(found.objects.entry(own).or_insert(d), d);
                }
            }
            for (key, &d) in &unions {
                if !key.iter().all(|&t| ends(self, t)) {
                    continue;
                }
                let mut own: Vec<TyId> = key.iter().map(|&t| self.canon(t)).collect();
                own.sort_unstable();
                own.dedup();
                if own != **key {
                    first(found.unions.entry(own).or_insert(d), d);
                }
            }
            let same = found == self.answered_shapes.named;
            self.answered_shapes.named = found;
            if same {
                break;
            }
            // What was made canonical without them may have taken another definition.
            self.anon = Default::default();
        }
        // A type no code has is no error: one that some has is asked for again.
        if self.unreduced.len() > mark {
            self.unreduced.truncate(mark);
            self.anon = Default::default();
        }
    }

    /// Sema's anonymous def with exactly these (canonical) fields, if lowering sees one.
    pub(in crate::lower) fn concrete_anon(&mut self, key: &Fields) -> Option<DefId> {
        let known = self.hir.anon_shapes().get(key).copied();
        known.or_else(|| self.answered_shapes().objects.get(key).copied())
    }

    /// Sema's union of exactly these (canonical) members, sorted.
    pub(in crate::lower) fn concrete_union(&mut self, members: &Vec<TyId>) -> Option<DefId> {
        let known = self.hir.union_shapes().get(members).copied();
        known.or_else(|| self.answered_shapes().unions.get(members).copied())
    }
}

#[cfg(test)]
mod tests {
    use super::State;
    use crate::lower::passes::lower_program_kept;
    use crate::LowerOptions;

    /// Std's shapes are not all made canonical for a program whose types are sema's.
    #[test]
    fn a_program_of_sema_s_shapes_does_not_look_at_all() {
        for (src, asked) in [
            (
                "function main() { const p = { a: 1 }; console.log(p.a); }",
                false,
            ),
            (GIVEN, true),
        ] {
            let hir = crate::tests::std_src::check_src(src);
            let opts = LowerOptions::default();
            let (.., cx) = lower_program_kept(&hir, &opts, false, true);
            assert_eq!(
                cx.unwrap().answered_shapes.state == State::Found,
                asked,
                "{src}"
            );
        }
    }

    /// `H<string>`'s function type says it throws, and no value of it does.
    const GIVEN: &str = "type H<T> = { run: (x: T) => void };
function call<T>(h: { h: H<T>; x: T }): void { h.h.run(h.x); }
function main() { call({ h: { run: (x: string) => console.log(x) }, x: \"a\" }); }";
}
