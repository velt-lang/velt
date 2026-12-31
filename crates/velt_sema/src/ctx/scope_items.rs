//! The names of a module's scope with their items ([`ScopeItems`]).

use std::rc::Rc;

use rustc_hash::FxHashMap;

use super::Item;

/// What a module exports, sorted by name (`collect::exports::all_exports`).
pub(crate) type Exports = Rc<[(String, Item)]>;

/// A module's own items and imports by name. The members of a namespace import (`import * as ns`)
/// are names `ns.x` too. They are kept as the exports of the module it names, which all modules
/// importing it share, and found when asked for: std's modules import a few hundred such
/// members each and use a few.
#[derive(Clone, Default)]
pub(crate) struct ScopeItems {
    names: FxHashMap<String, Item>,
    /// By the namespace's path (`ns`, `ns.sub`). A name of `names` goes before a member's.
    members: FxHashMap<String, Exports>,
    /// Some name of `names` has a dot in it.
    dotted: bool,
}

impl ScopeItems {
    pub fn get(&self, name: &str) -> Option<&Item> {
        self.names.get(name).or_else(|| self.member(name))
    }

    /// The member `name` of a namespace. A member's own name can have dots (`N.x` of a
    /// `namespace N` the module exports), so each dot may be the one after the path.
    fn member(&self, name: &str) -> Option<&Item> {
        if self.members.is_empty() {
            return None;
        }
        name.match_indices('.').find_map(|(dot, _)| {
            let all = self.members.get(&name[..dot])?;
            let x = &name[dot + 1..];
            let i = all.binary_search_by(|(n, _)| n.as_str().cmp(x)).ok()?;
            Some(&all[i].1)
        })
    }

    pub fn contains_key(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    pub fn insert(&mut self, name: String, item: Item) {
        self.dotted |= name.contains('.');
        self.names.insert(name, item);
    }

    /// Unbinds `name`, which is no member of a namespace.
    pub fn remove(&mut self, name: &str) {
        self.names.remove(name);
    }

    /// Bind each of `exports` as `path.x`.
    pub fn insert_members(&mut self, path: &str, exports: &Exports) {
        if self.dotted || self.members.contains_key(path) {
            // A name there may be one of these, which the later one replaces.
            for (x, it) in exports.iter() {
                self.insert(format!("{path}.{x}"), *it);
            }
            return;
        }
        self.members.insert(path.to_string(), exports.clone());
    }

    /// Is a name `path.x` bound?
    pub fn has_members(&self, path: &str) -> bool {
        let below = |n: &str| n.strip_prefix(path).is_some_and(|x| x.starts_with('.'));
        self.dotted && self.names.keys().any(|n| below(n))
            || (self.members.iter()).any(|(p, all)| {
                let rest = path
                    .strip_prefix(p.as_str())
                    .and_then(|x| x.strip_prefix('.'));
                !all.is_empty() && (p == path || below(p))
                    || rest.is_some_and(|sub| {
                        let under =
                            |x: &str| x.strip_prefix(sub).is_some_and(|y| y.starts_with('.'));
                        all.iter().any(|(x, _)| under(x))
                    })
            })
    }

    /// Each `x` of the names `path.x`.
    pub fn members_of(&self, path: &str) -> Vec<String> {
        let below = |n: &str| Some(n.strip_prefix(path)?.strip_prefix('.')?.to_string());
        let mut out: Vec<String> = self.names.keys().filter_map(|n| below(n)).collect();
        for (p, all) in &self.members {
            if p == path {
                out.extend(all.iter().map(|(x, _)| x.clone()));
            } else if let Some(sub) = below(p) {
                out.extend(all.iter().map(|(x, _)| format!("{sub}.{x}")));
            } else if let Some(sub) = path
                .strip_prefix(p.as_str())
                .and_then(|x| x.strip_prefix('.'))
            {
                let under = |x: &str| Some(x.strip_prefix(sub)?.strip_prefix('.')?.to_string());
                out.extend(all.iter().filter_map(|(x, _)| under(x)));
            }
        }
        out
    }

    /// Every item, some more than once.
    pub fn values(&self) -> impl Iterator<Item = &Item> {
        let members = self.members.values().flat_map(|all| all.iter());
        self.names.values().chain(members.map(|(_, it)| it))
    }

    /// Every name with its item, each once.
    pub fn all(&self) -> FxHashMap<String, Item> {
        let mut out = FxHashMap::default();
        for (path, all) in &self.members {
            out.extend(all.iter().map(|(x, it)| (format!("{path}.{x}"), *it)));
        }
        out.extend(self.names.iter().map(|(n, it)| (n.clone(), *it)));
        out
    }

    /// Take over the names of `from` this scope lacks, `each` told of those that are no
    /// namespace import's members.
    pub fn inherit(&mut self, from: &ScopeItems, mut each: impl FnMut(&str)) {
        for (name, item) in &from.names {
            if !self.contains_key(name) {
                each(name);
                self.insert(name.clone(), *item);
            }
        }
        for (path, all) in &from.members {
            if self.has_members(path) {
                for (x, it) in all.iter() {
                    let name = format!("{path}.{x}");
                    if !self.contains_key(&name) {
                        self.insert(name, *it);
                    }
                }
            } else {
                self.members.insert(path.clone(), all.clone());
            }
        }
    }
}

crate::units::codec::structs! {
    ScopeItems { names, members, dotted }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exports(names: &[(&str, u32)]) -> Exports {
        let mut all: Vec<_> = (names.iter())
            .map(|(n, i)| (n.to_string(), Item::Alias(*i)))
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all.into()
    }

    /// A namespace's members answer as names of the scope would, whether they are kept as the
    /// module's exports or written out: the same names bound in either way.
    #[test]
    fn members_are_names_of_the_scope() {
        let (ns, sub) = (
            exports(&[("a", 1), ("N.x", 2), ("b", 3)]),
            exports(&[("a", 4)]),
        );
        let mut kept = ScopeItems::default();
        kept.insert("own".into(), Item::Alias(0));
        kept.insert_members("ns", &ns);
        kept.insert_members("ns.sub", &sub);
        assert_eq!((kept.names.len(), kept.members.len()), (1, 2));
        // The name with a dot comes first here: every member is written out.
        let mut written = ScopeItems::default();
        written.insert("ns.b".into(), Item::Alias(9));
        written.insert("own".into(), Item::Alias(0));
        written.insert_members("ns", &ns);
        written.insert_members("ns.sub", &sub);
        assert!(written.members.is_empty());
        for s in [&kept, &written] {
            for (name, i) in [
                ("own", 0),
                ("ns.a", 1),
                ("ns.N.x", 2),
                ("ns.b", 3),
                ("ns.sub.a", 4),
            ] {
                assert_eq!(s.get(name), Some(&Item::Alias(i)), "{name}");
            }
            for name in [
                "a", "ns", "ns.", "ns.c", "ns.sub", "ns.sub.b", "sub.a", "ns.N", ".a",
            ] {
                assert!(!s.contains_key(name), "{name}");
            }
            assert!(s.has_members("ns") && s.has_members("ns.sub") && s.has_members("ns.N"));
            assert!(!s.has_members("own") && !s.has_members("n") && !s.has_members("sub"));
            let mut members = s.members_of("ns");
            members.sort();
            assert_eq!(members, ["N.x", "a", "b", "sub.a"]);
            assert_eq!(s.all().len(), 5);
        }
        // A later name replaces a member, and the scope of generated code takes over what it lacks.
        kept.insert("ns.a".into(), Item::Alias(7));
        assert_eq!(kept.get("ns.a"), Some(&Item::Alias(7)));
        let mut own = ScopeItems::default();
        own.insert("own".into(), Item::Alias(8));
        own.inherit(&kept, |_| ());
        assert_eq!(own.get("own"), Some(&Item::Alias(8)));
        assert_eq!(own.get("ns.a"), Some(&Item::Alias(7)));
        assert_eq!(own.get("ns.sub.a"), Some(&Item::Alias(4)));
    }
}
