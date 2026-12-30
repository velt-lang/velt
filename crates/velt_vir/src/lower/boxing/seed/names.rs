//! What a seed calls types and definitions. A type's spelling (`Cx::type_key`) names a definition as
//! the program does, and several can have one name: the object literals that implement one
//! interface, the interfaces made for literals of one shape, local classes of two functions. For a
//! build they are numbered ([`Names`]), so that the next build of an unchanged program counts each as
//! this one did. A definition of the name added, removed or moved shifts the numbers: another one is then
//! counted without need, if it belongs in the set (set_kinds.rs), never too little.

use rustc_hash::FxHashMap;
use velt_sema::hir::{AdtDef, AdtKind, Def, DefId, EnumDef, TyId, TyKind};

use crate::lower::{record, Cx};

/// So deep a type is looked into for definitions that have a number: two types that differ only below
/// that have one name.
const DEPTH: u32 = 6;

/// The definitions that share their name with another one, by their place among those, and every generic
/// object type and union, which has no name of its own. Empty for a seed
/// of `velt dev`: an edit can make the second literal the first one, and the running program's
/// objects are compared by these names.
#[derive(Default, Clone)]
pub(in crate::lower) struct Names(std::rc::Rc<FxHashMap<DefId, u32>>);

impl Cx<'_> {
    /// The numbers of this program's definitions, the same in the next build of an unchanged program.
    pub(super) fn numbered_names(&self) -> &Names {
        self.name_numbers.get_or_init(|| self.find_numbered_names())
    }

    fn find_numbered_names(&self) -> Names {
        let mut numbers: FxHashMap<DefId, u32> = FxHashMap::default();
        // Of each name, the first definition and how many there are.
        let mut named: FxHashMap<&str, (DefId, u32)> = FxHashMap::default();
        let mut shapes: FxHashMap<&str, u32> = FxHashMap::default();
        for (i, d) in self.hir.all_defs(record::between()).iter().enumerate() {
            if self.types.left.has_def(DefId(i as u32)) {
                continue;
            }
            let name = match d {
                // Written as their members.
                Def::Adt(AdtDef {
                    kind: AdtKind::Anon,
                    generics,
                    name,
                    ..
                })
                | Def::Enum(EnumDef {
                    is_union: true,
                    generics,
                    name,
                    ..
                }) => {
                    if *generics > 0 {
                        let n = shapes.entry(name).or_default();
                        numbers.insert(DefId(i as u32), *n);
                        *n += 1;
                    }
                    continue;
                }
                Def::Adt(a) => &a.name,
                Def::Enum(e) => &e.name,
                Def::Interface(i) => &i.name,
                _ => continue,
            };
            // Std's too: `std/prelude/errors::ErrorOptions` is two.
            let d = DefId(i as u32);
            let (first, n) = named.entry(name).or_insert((d, 0));
            if *n > 0 {
                numbers.insert(*first, 0);
                numbers.insert(d, *n);
            }
            *n += 1;
        }
        Names(numbers.into())
    }

    /// The name of type `t` in a seed.
    pub(super) fn seed_type_name(&self, t: TyId, names: &Names) -> String {
        let mut name = self.type_key(t);
        if !names.0.is_empty() {
            self.add_numbers(t, names, 0, &mut name);
        }
        name
    }

    /// Adds the numbers of the definitions in `t` to `out`.
    fn add_numbers(&self, t: TyId, names: &Names, depth: u32, out: &mut String) {
        if depth == DEPTH || self.is_ph(t) {
            return;
        }
        let mut each = |ts: &[TyId]| {
            ts.iter()
                .for_each(|&t| self.add_numbers(t, names, depth + 1, out));
        };
        match self.raw_kind(t) {
            TyKind::Adt(d, args) => {
                match self.hir.def(*d) {
                    Def::Adt(a) if a.kind == AdtKind::Anon => {
                        a.fields.iter().for_each(|f| each(&[f.ty]));
                    }
                    Def::Enum(e) if e.is_union => {
                        e.variants.iter().for_each(|v| each(&v.payload));
                    }
                    _ => {}
                }
                each(args);
                if let Some(shape) = self.generic_shape(*d).filter(|_| names.0.contains_key(d)) {
                    out.push_str(" of ");
                    out.push_str(shape);
                }
                names.number(*d, out);
            }
            TyKind::Dyn(d, args) => {
                each(args);
                names.number(*d, out);
            }
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) | TyKind::Ptr(e) => {
                each(&[*e]);
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => each(&[*a, *b]),
            TyKind::Tuple(ts) => each(ts),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } => {
                each(params);
                each(&[*ret, *throws]);
            }
            _ => {}
        }
    }

    /// How `d` is written, a generic object type or union.
    pub(super) fn generic_shape(&self, d: DefId) -> Option<&str> {
        match self.hir.all_defs(record::between()).get(d.0 as usize)? {
            Def::Adt(a) if a.kind == AdtKind::Anon && a.generics > 0 => Some(&a.name),
            Def::Enum(e) if e.is_union && e.generics > 0 => Some(&e.name),
            _ => None,
        }
    }

    /// The name of definition `d` in a seed; `None` for one that has no name of its own.
    pub(super) fn seed_def_name(&self, d: DefId, names: &Names) -> Option<String> {
        let mut name = self.plain_def_name(d)?;
        names.number(d, &mut name);
        Some(name)
    }

    /// A definition's qualified name, when it has one that names it alone (not an anonymous object
    /// type, which is structural and `recursive_objects` finds again).
    pub(super) fn plain_def_name(&self, d: DefId) -> Option<String> {
        match self.hir.all_defs(record::between()).get(d.0 as usize)? {
            Def::Adt(a) if a.kind == AdtKind::Anon => None,
            Def::Adt(a) => Some(format!("adt {}", a.name)),
            Def::Enum(e) => Some(format!("enum {}", e.name)),
            Def::Interface(i) => Some(format!("iface {}", i.name)),
            Def::Fn(f) => Some(format!("fn {}", f.name)),
            _ => None,
        }
    }
}

impl Names {
    fn number(&self, d: DefId, out: &mut String) {
        if let Some(n) = self.0.get(&d) {
            out.push('#');
            out.push_str(&n.to_string());
        }
    }
}
