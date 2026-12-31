//! What a type is made of, and the types nobody declared that have themselves in them: a style with a list of
//! styles in it. A name by structure would have no end there.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::hir::{self, Def, DefId, TyId, TyKind, TyOp};

/// Is `name` a type's text, not the name of a declaration? One of those ends in an identifier after its module's
/// path, which may have any character a file's name has.
pub(super) fn is_text(name: &str) -> bool {
    let own = name.rsplit("::").next().unwrap_or(name);
    crate::iface_names::is_text(name) || own.contains(['|', '['])
}

/// The text that stands for the name of a type nobody declared.
pub(super) fn name(def: &Def) -> Option<&str> {
    let name = match def {
        Def::Adt(a) => &a.name,
        Def::Enum(e) => &e.name,
        Def::Interface(i) => &i.name,
        Def::Fn(_) | Def::ExternFn(_) | Def::Global(_) | Def::Absent => return None,
    };
    Some(name.as_str()).filter(|name| is_text(name))
}

/// `kind` without the numbers in it, its definition, and the types in it. The first is `None` for a form that
/// sema has by a number of its own: another program's of that number is another form.
pub(super) fn parts(kind: &TyKind) -> (Option<String>, Option<DefId>, Vec<TyId>) {
    let of = |what: &str, of: &[TyId]| (Some(what.to_string()), None, of.to_vec());
    match kind {
        TyKind::Adt(d, args) => (Some("adt".into()), Some(*d), args.clone()),
        TyKind::Dyn(d, args) => (Some("dyn".into()), Some(*d), args.clone()),
        TyKind::Closure(d) => (Some("closure".into()), Some(*d), vec![]),
        TyKind::Array(x) => of("array", &[*x]),
        TyKind::Shared(x) => of("shared", &[*x]),
        TyKind::Ptr(x) => of("ptr", &[*x]),
        TyKind::Map(a, b) => of("map", &[*a, *b]),
        TyKind::Result(a, b) => of("result", &[*a, *b]),
        TyKind::Promise(a, b) => of("promise", &[*a, *b]),
        TyKind::Tuple(xs) => of("tuple", xs),
        TyKind::Option(x, nothing) => of(&format!("option {nothing:?}"), &[*x]),
        TyKind::Op(op, args) => match op {
            TyOp::Alias(_) | TyOp::Convert(_) | TyOp::Inline(_) | TyOp::ErrSite(_) => {
                (None, None, args.clone())
            }
            // (The number of the tuple's part that is spread.)
            TyOp::Intersect | TyOp::Spread | TyOp::Assign | TyOp::TupleRest(_) => {
                of(&format!("op {op:?}"), args)
            }
        },
        TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } => of(
            &format!("function {rest}"),
            &[params, &[*ret, *throws][..]].concat(),
        ),
        // No definition and no other type is in these.
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Unit
        | TyKind::Never
        | TyKind::Error
        | TyKind::Symbol
        | TyKind::Param(_)
        | TyKind::Literal(_)
        | TyKind::Simd(_) => of(&format!("{kind:?}"), &[]),
    }
}

/// The types that the structure of an undeclared type has.
fn within(def: &Def) -> Vec<TyId> {
    let fields = |f: &[hir::FieldDef]| f.iter().map(|f| f.ty).collect::<Vec<_>>();
    match def {
        Def::Adt(a) => [fields(&a.fields), a.base.into_iter().collect()].concat(),
        Def::Enum(e) => e.variants.iter().flat_map(|v| v.payload.clone()).collect(),
        Def::Interface(i) => {
            let throws = i.methods.iter().filter_map(|m| m.throws).collect();
            [fields(&i.fields), throws].concat()
        }
        Def::Fn(_) | Def::ExternFn(_) | Def::Global(_) | Def::Absent => vec![],
    }
}

/// The text of a type without the digests in it (`…b96b35c33fdaba97` for a long part, `@…` after an
/// interface's), which are made of the program's names.
pub(super) fn without_digests(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['…', '@']) {
        let (before, mark) = rest.split_at(at);
        let end = mark.chars().next().map_or(0, char::len_utf8);
        out.push_str(before);
        out.push_str(&mark[..end]);
        let digits = mark[end..]
            .bytes()
            .take_while(u8::is_ascii_hexdigit)
            .count();
        rest = &mark[end + if digits >= 16 { digits } else { 0 }..];
    }
    out + rest
}

/// The undeclared types of `p`, each after those it has in it, and those that have themselves in them with a
/// number for the ones that have each other.
pub(super) struct Rings {
    pub order: Vec<DefId>,
    pub of: FxHashMap<DefId, usize>,
}

impl Rings {
    /// One walk (Tarjan's), without recursion: types nest as deep as a program has them.
    pub fn new(p: &hir::Program) -> Rings {
        let undeclared = |d: DefId| {
            p.defs
                .get(d.0 as usize)
                .is_some_and(|def| name(def).is_some())
        };
        // The undeclared ones directly in one: behind other types, but not in one of their own.
        let next = |d: DefId| {
            let (mut work, mut seen) = (within(p.def(d)), FxHashSet::default());
            let mut found = vec![];
            while let Some(t) = work.pop() {
                if seen.insert(t) {
                    let (_, d, of) = parts(p.types.kind(t));
                    found.extend(d.filter(|d| undeclared(*d)));
                    work.extend(of);
                }
            }
            found
        };
        let mut rings = Rings {
            order: vec![],
            of: FxHashMap::default(),
        };
        // When each was met, and the first met that it reaches of those still open.
        let mut met: FxHashMap<DefId, (usize, usize)> = FxHashMap::default();
        let mut open: Vec<DefId> = vec![];
        let mut done: FxHashSet<DefId> = FxHashSet::default();
        for first in (0..p.defs.len() as u32)
            .map(DefId)
            .filter(|d| undeclared(*d))
        {
            if met.contains_key(&first) {
                continue;
            }
            let mut path: Vec<(DefId, Vec<DefId>, bool)> = vec![];
            let mut enter = Some(first);
            loop {
                if let Some(d) = enter.take() {
                    let at = met.len();
                    met.insert(d, (at, at));
                    open.push(d);
                    let next = next(d);
                    let has_itself = next.contains(&d);
                    path.push((d, next, has_itself));
                }
                let Some((d, next, has_itself)) = path.last_mut() else {
                    break;
                };
                let d = *d;
                if let Some(n) = next.pop() {
                    match met.get(&n) {
                        None => enter = Some(n),
                        Some(&(at, _)) if !done.contains(&n) => {
                            let low =
                                &mut met.get_mut(&d).expect("ICE: a type on the path was met").1;
                            *low = (*low).min(at);
                        }
                        Some(_) => {}
                    }
                    continue;
                }
                let has_itself = *has_itself;
                path.pop();
                let (at, low) = met[&d];
                if let Some((around, ..)) = path.last() {
                    let of = &mut met
                        .get_mut(around)
                        .expect("ICE: a type on the path was met")
                        .1;
                    *of = (*of).min(low);
                }
                if low == at {
                    let from = open.iter().rposition(|o| *o == d).unwrap_or_default();
                    let ring = open.split_off(from);
                    done.extend(&ring);
                    if ring.len() > 1 || has_itself {
                        rings.of.extend(ring.iter().map(|m| (*m, at)));
                    }
                    rings.order.extend(ring);
                }
            }
        }
        rings
    }
}

#[cfg(test)]
mod tests {
    use super::without_digests;

    #[test]
    fn a_text_loses_its_digests_alone() {
        for (text, plain) in [
            ("{ a: …b96b35c33fdaba97, b: string }", "{ a: …, b: string }"),
            ("<T>(T) => void@0123456789abcdef", "<T>(T) => void@"),
            ("\"…\" | \"@media\" | …b96b", "\"…\" | \"@media\" | …b96b"),
            ("string | null", "string | null"),
        ] {
            assert_eq!(without_digests(text), plain);
        }
    }
}
