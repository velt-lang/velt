//! `perf/cycle-capable` (docs/internals/design/cycles.md "The lint"): a type whose values can
//! be part of a reference cycle, which counting never frees. An evidence rule: the compiler's
//! cycle analysis gives the records (veltc turns `velt_vir::CycleSite`s into them), and this
//! places each at the field or capture of the package that closes the cycle, once per place,
//! with a fix-it to `weak` where that compiles today.

use std::collections::HashSet;
use std::path::PathBuf;

use velt_common::{Applicability, Diagnostic, FileId, Fix, SourceMap, Span};
use velt_sema::SourceModule;
use velt_syntax::ast;
use velt_syntax::visit::{walk_module, Visit};

use crate::perf::file_profiles;
use crate::{Finding, Levels, Profile, ProfiledFix, Profiles};

pub const CYCLE_CAPABLE: &str = "perf/cycle-capable";

/// A place in a file of the checked program, by path and byte offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct At {
    pub file: PathBuf,
    pub offset: u32,
}

/// An edge of the cycle as the source writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edge {
    /// Field `field` of the class declared at `class` (named `name`).
    Field {
        class: At,
        name: String,
        field: String,
        /// The field is a back link, and `weak` before its type checks (`velt_vir::CycleEdge`).
        weak_fix: bool,
        /// A back link that cannot be `weak` as the program stands: why (`no fix: …`).
        no_fix: Option<String>,
    },
    /// The closure at `closure` captures `var`.
    Capture {
        closure: At,
        var: String,
        /// The capture can close a cycle where `var` is declared (`velt_vir::CycleEdge::Capture`).
        closes: bool,
        /// `var` holds a function value.
        function: bool,
    },
}

/// A cycle-capable entry of the program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CycleCapable {
    /// `class TreeNode`, `TreeNode[]`, …
    pub entry: String,
    /// A class's declaration.
    pub decl: Option<At>,
    /// The cyclic component of the ownership graph: entries of one share their cycles, and are
    /// reported together.
    pub component: u32,
    /// A shortest cycle through the entry, entry first and last.
    pub cycle: Vec<String>,
    /// The written edges out of the entry that stay in its component.
    pub edges: Vec<Edge>,
}

/// Where a component is reported in the loaded program.
struct Place {
    span: Span,
    /// The span of the field's type, for the fix.
    fix_ty: Option<Span>,
    /// Why a back link placed here gets no fix.
    no_fix: Option<String>,
    what: String,
    /// The entry whose cycle passes here.
    item: usize,
}

/// The findings for `items` at the package's levels, one per cyclic component, at the field or
/// capture of the package that closes it. Places in std are never reported; in a dependency's
/// files only with `deps`, as notes without fixes.
pub fn cycle_capable(
    items: &[CycleCapable],
    modules: &[SourceModule],
    sm: &SourceMap,
    profiles: &Profiles,
    levels: &Levels,
    deps: bool,
) -> Vec<Diagnostic> {
    let profile_of = file_profiles(modules, sm, profiles);
    let of_span = |s: Span| (profile_of.get(&s.file).copied()).unwrap_or(Profile::Dependency);
    let mut groups: Vec<(u32, Vec<usize>)> = vec![];
    for (i, item) in items.iter().enumerate() {
        match groups.iter_mut().find(|(c, _)| *c == item.component) {
            Some((_, v)) => v.push(i),
            None => groups.push((item.component, vec![i])),
        }
    }
    let mut seen = HashSet::new();
    let mut out = vec![];
    for (_, group) in groups {
        let Some(place) = place(items, &group, modules, sm, &of_span, deps) else {
            continue;
        };
        if !seen.insert(place.span) {
            continue;
        }
        let named = |i: usize| {
            let decl = items[i].decl.as_ref().and_then(|d| resolve(d, sm));
            decl.and_then(|(f, _)| modules.iter().find(|m| m.file == f))
                .is_some_and(|m| !m.is_std)
        };
        let finding = finding(&place, items, &group, &named);
        let profile = of_span(place.span);
        if profile == Profile::Dependency {
            let mut d = crate::report(finding, Profile::Native, &|_| Profile::Dependency, levels);
            if let Some(d) = d.as_mut() {
                d.severity = velt_common::Severity::Note;
                d.notes
                    .insert(0, "in a dependency: report it to its authors".into());
            }
            out.extend(d);
            continue;
        }
        out.extend(crate::report(finding, profile, &of_span, levels));
    }
    out
}

/// Where a component is reported: a field that can be made `weak`, else a capture, else another
/// field, else a class's declaration, the first in the entries' cycles in a reported file (not
/// std's; a dependency's with `deps`); else nowhere.
fn place(
    items: &[CycleCapable],
    group: &[usize],
    modules: &[SourceModule],
    sm: &SourceMap,
    of_span: &dyn Fn(Span) -> Profile,
    deps: bool,
) -> Option<Place> {
    let module_of = |file: FileId| modules.iter().find(|m| m.file == file);
    let in_package = |(f, at): (FileId, u32)| {
        module_of(f).is_some_and(|m| !m.is_std)
            && of_span(Span::new(f, at, at)) != Profile::Dependency
    };
    // A component with no class of the package (a dependency's signals and their reactions, a
    // std server and the closure that closes it) is not the package's to fix, even where one of
    // its closures captures a value of it: with `deps` it goes to the dependency, else nowhere.
    // A component of closures alone is the package's when one of its captures written there
    // closes a cycle where its variable is declared (two arrows that call each other, an array
    // or an object holding the closure that captures it), and it is placed at such a capture: a
    // capture of a parameter (a middleware's `next`, `compose(fs)`'s array), or of a local
    // nothing puts this closure back into, only shares a type with the closure.
    let class_items = group
        .iter()
        .filter(|&&i| items[i].entry.starts_with("class "));
    let own = if class_items.clone().next().is_some() {
        class_items.into_iter().any(|&i| {
            (items[i].decl.as_ref())
                .and_then(|d| resolve(d, sm))
                .is_some_and(in_package)
        })
    } else {
        closures_alone(items, group)
            && closing(items, group).any(|e| match e {
                Edge::Capture { closure, .. } => resolve(closure, sm).is_some_and(in_package),
                Edge::Field { .. } => false,
            })
    };
    let alone = closures_alone(items, group);
    let reported = |m: &SourceModule, s: Span| {
        let dep = of_span(s) == Profile::Dependency;
        !m.is_std && if own { deps || !dep } else { deps && dep }
    };
    let mut best: Option<(u8, Place)> = None;
    // The package's own component goes to a place of the package before one of a dependency,
    // with `--deps` too: the dependency's is only a fallback.
    let mut offer = |rank: u8, p: Place| {
        let rank = rank
            + if own && of_span(p.span) == Profile::Dependency {
                10
            } else {
                0
            };
        if best.as_ref().is_none_or(|(r, _)| rank < *r) {
            best = Some((rank, p));
        }
    };
    for &i in group {
        let item = &items[i];
        for e in written(&item.edges) {
            match e {
                Edge::Field {
                    class,
                    name,
                    field,
                    weak_fix,
                    no_fix,
                } => {
                    let Some((file, at)) = resolve(class, sm) else {
                        continue;
                    };
                    let Some(module) = module_of(file) else {
                        continue;
                    };
                    let Some((span, ty)) = find_field(module, at, name, field) else {
                        continue;
                    };
                    if !reported(module, span) {
                        continue;
                    }
                    let fix_ty = ty.filter(|_| *weak_fix);
                    // A back link, with or without its fix, is where the cycle is closed.
                    let rank = if fix_ty.is_some() || no_fix.is_some() {
                        0
                    } else {
                        2
                    };
                    let what = format!("its field `{field}`");
                    offer(
                        rank,
                        Place {
                            span,
                            fix_ty,
                            no_fix: no_fix.clone(),
                            what,
                            item: i,
                        },
                    );
                }
                Edge::Capture {
                    closure,
                    var,
                    closes,
                    ..
                } => {
                    // Of closures alone, only a capture that closes the cycle is where it is.
                    if alone && !closes {
                        continue;
                    }
                    let Some((file, at)) = resolve(closure, sm) else {
                        continue;
                    };
                    let Some(module) = module_of(file) else {
                        continue;
                    };
                    let span = Span::new(file, at, at);
                    if !reported(module, span) {
                        continue;
                    }
                    let what = format!("this closure's capture of `{var}`");
                    offer(
                        1,
                        Place {
                            span,
                            fix_ty: None,
                            no_fix: None,
                            what,
                            item: i,
                        },
                    );
                }
            }
        }
        let Some((file, at)) = item.decl.as_ref().and_then(|d| resolve(d, sm)) else {
            continue;
        };
        let Some(module) = module_of(file) else {
            continue;
        };
        let span = class_name_at(module, at).unwrap_or(Span::new(file, at, at));
        if reported(module, span) {
            let what = "a field of a class it holds".into();
            offer(
                3,
                Place {
                    span,
                    fix_ty: None,
                    no_fix: None,
                    what,
                    item: i,
                },
            );
        }
    }
    best.map(|(_, p)| p)
}

/// How the analysis's name of a graph node reads in a finding.
fn display(node: &str) -> String {
    let node = node.replace(" throws never", "");
    match node.strip_prefix("class ") {
        Some(c) => format!("`{}`", short(c)),
        None if node.starts_with("closure environments of ") => "a closure".into(),
        None => format!("`{}`", node.strip_prefix("fn").unwrap_or(&node)),
    }
}

/// The classes and closures of a cycle, as a finding shows it (the arrays, maps and nullable
/// types between them are left out).
fn shown(cycle: &[String]) -> Vec<String> {
    (cycle.iter())
        .filter(|n| n.starts_with("class ") || n.starts_with("closure environments of "))
        .map(|n| display(n))
        .collect()
}

/// `named`: the entry is a class the program declares (not std's), which the message names.
fn finding(
    place: &Place,
    items: &[CycleCapable],
    group: &[usize],
    named: &dyn Fn(usize) -> bool,
) -> Finding {
    let mut names: Vec<String> = (group.iter())
        .filter(|&&i| items[i].entry.starts_with("class ") && named(i))
        .map(|&i| display(&items[i].entry))
        .collect();
    if names.is_empty() {
        names.push(display(&items[place.item].entry));
    }
    let mut cycle = shown(&items[place.item].cycle);
    if cycle.is_empty() {
        cycle = items[place.item].cycle.iter().map(|n| display(n)).collect();
    }
    let mut notes = vec![
        format!("the cycle: {}", cycle.join(" -> ")),
        "counting alone cannot free a cycle: until the cycle collector (#3119) lands, the \
         objects of a cycle the program lets go of stay allocated (Node frees them); with it, \
         every object of these types is traced at its collections, which a `weak` back \
         reference avoids"
            .to_string(),
    ];
    let mut fixes = vec![];
    match place.fix_ty {
        Some(ty) => {
            notes.push(
                "a `weak` field does not keep its target alive, and reads `null` once it is gone: \
                 an object reached only through it (a node kept only by a child's `parent`) is freed, \
                 so it is right only while something else keeps the holder for as long as each of \
                 its children is used (a child returned or kept after its holder is dropped reads \
                 `null`), which the compiler cannot prove"
                    .into(),
            );
            // Whether the holder outlives its children is a fact of the whole program: the
            // edit is only ever applied by hand.
            fixes.push(ProfiledFix {
                fix: Fix::replace(
                    "make the field `weak`".to_string(),
                    Span::new(ty.file, ty.lo, ty.lo),
                    "weak ",
                    Applicability::Manual,
                ),
                portable: false,
            });
        }
        None => notes.extend(place.no_fix.as_ref().map(|why| format!("no fix: {why}"))),
    }
    let mut closes = closing(items, group).peekable();
    let calls = closes.peek().is_some()
        && closes.all(|e| matches!(e, Edge::Capture { function: true, .. }));
    if closures_alone(items, group) && calls {
        notes.push(
            "closures that call each other through the `const`s that hold them keep each other \
             alive; nested `function` declarations call each other without holding one another; \
             `// velt-allow(perf/cycle-capable): why` acknowledges an intended cycle"
                .into(),
        );
    } else if place.fix_ty.is_none() {
        notes.push(
            "a back reference that should not keep its target alive can be a `weak T | null` \
             field, or a closure can capture a `weak` local (`const self: weak C | null = this`, \
             read as `const t = self; if (t !== null) …`); \
             `// velt-allow(perf/cycle-capable): why` acknowledges an intended cycle"
                .into(),
        );
    }
    Finding {
        code: CYCLE_CAPABLE,
        span: place.span,
        message: format!(
            "{} can be part of a reference cycle through {}",
            names.join(", "),
            place.what
        ),
        notes,
        fixes,
    }
}

/// Is the component `group` one of closures alone: no class among its entries nor on their
/// cycles, and no written edge a field?
fn closures_alone(items: &[CycleCapable], group: &[usize]) -> bool {
    group.iter().all(|&i| {
        let item = &items[i];
        !item.entry.starts_with("class ")
            && !item.cycle.iter().any(|n| n.starts_with("class "))
            && written(&item.edges).all(|e| matches!(e, Edge::Capture { .. }))
    })
}

/// The written captures of `group` that close a cycle where their variable is declared
/// (`Edge::Capture::closes`).
fn closing<'a>(items: &'a [CycleCapable], group: &'a [usize]) -> impl Iterator<Item = &'a Edge> {
    (group.iter())
        .flat_map(|&i| written(&items[i].edges))
        .filter(|e| matches!(e, Edge::Capture { closes: true, .. }))
}

/// The loaded file and offset of `at`.
fn resolve(at: &At, sm: &SourceMap) -> Option<(FileId, u32)> {
    let wanted = velt_tscompat::canonical(&at.file);
    let (file, f) = sm
        .files()
        .find(|(_, f)| velt_tscompat::canonical(&f.path) == wanted)?;
    (at.offset as usize <= f.text().len()).then_some((file, at.offset))
}

/// The class declarations of `module` (nested ones too) with their items' spans.
fn classes(module: &SourceModule) -> Vec<(Span, &ast::TypeDecl)> {
    struct Find<'a> {
        out: Vec<(Span, &'a ast::TypeDecl)>,
    }
    impl<'a> Visit<'a> for Find<'a> {
        fn item(&mut self, item: &'a ast::Item) {
            if let ast::ItemKind::Class(t) = &item.kind {
                self.out.push((item.span, t));
            }
        }
    }
    let mut find = Find { out: vec![] };
    walk_module(&module.ast, &mut find);
    find.out
}

/// The class declared at `at` (its item or its name contains it) named `name`.
fn class_at<'m>(
    module: &'m SourceModule,
    at: u32,
    name: Option<&str>,
) -> Option<&'m ast::TypeDecl> {
    let inside = |s: Span| s.lo <= at && at <= s.hi;
    classes(module)
        .into_iter()
        .filter(|(s, t)| {
            (inside(*s) || inside(t.name.span)) && name.is_none_or(|n| t.name.name == n)
        })
        // The innermost one: a class declared in a method of another.
        .min_by_key(|(s, _)| s.hi - s.lo)
        .map(|(_, t)| t)
}

/// The name of the class declared at `at`.
fn class_name_at(module: &SourceModule, at: u32) -> Option<Span> {
    class_at(module, at, None).map(|t| t.name.span)
}

/// The field `field` declared in the body of class `name` at `at`: its name and its type.
fn find_field(
    module: &SourceModule,
    at: u32,
    name: &str,
    field: &str,
) -> Option<(Span, Option<Span>)> {
    let t = class_at(module, at, Some(short(name)))?;
    let f = t
        .fields
        .iter()
        .find(|f| f.name.name == field && !f.is_static)?;
    Some((f.name.span, written_weakable(&f.ty).then_some(f.ty.span)))
}

/// The edges the source writes: not a capture of a compiler-made local (`#adapted0`, the
/// variable of an adapter closure the compiler wraps a function value in).
fn written(edges: &[Edge]) -> impl Iterator<Item = &Edge> {
    edges
        .iter()
        .filter(|e| !matches!(e, Edge::Capture { var, .. } if var.starts_with('#')))
}

/// A name as its declaration writes it: the analysis qualifies those of other modules
/// (`a::Node`, `std/prelude/map::Map`).
fn short(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

/// Is the written type `C | null`, `C` a type name, where `weak C | null` parses and checks? Not
/// an alias (`type Link = C | null`), `null | C`, nor `C | undefined`.
fn written_weakable(ty: &ast::TypeExpr) -> bool {
    let ast::TypeExprKind::Union(parts) = &ty.kind else {
        return false;
    };
    fn name(t: &ast::TypeExpr) -> Option<&str> {
        match &t.kind {
            ast::TypeExprKind::Named { path, .. } if path.len() == 1 => Some(path[0].name.as_str()),
            _ => None,
        }
    }
    match &parts[..] {
        [c, n] => {
            // Written as is: `(C | null)` parses as the union, and `weak (C | null)` does not check.
            c.span.lo == ty.span.lo
                && matches!(n.kind, ast::TypeExprKind::Null)
                && name(c).is_some_and(|c| c != "undefined")
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(offset: u32) -> At {
        At {
            file: PathBuf::from("main.velt"),
            offset,
        }
    }

    #[test]
    fn compiler_made_captures_are_no_written_edges() {
        let edges = vec![
            Edge::Capture {
                closure: at(1),
                var: "#adapted0".into(),
                closes: false,
                function: false,
            },
            Edge::Capture {
                closure: at(2),
                var: "b".into(),
                closes: true,
                function: true,
            },
            Edge::Field {
                class: at(3),
                name: "Btn".into(),
                field: "onClick".into(),
                weak_fix: false,
                no_fix: None,
            },
        ];
        let kept: Vec<&Edge> = written(&edges).collect();
        assert_eq!(kept, vec![&edges[1], &edges[2]]);
    }

    /// The type of field `p` of class `A` in `src`.
    fn field_ty(src: &str) -> ast::TypeExpr {
        let (m, _) = velt_syntax::parse_file(FileId(0), src);
        let t = (m.items.iter())
            .find_map(|i| match &i.kind {
                ast::ItemKind::Class(t) => Some(t),
                _ => None,
            })
            .unwrap();
        t.fields
            .iter()
            .find(|f| f.name.name == "p")
            .unwrap()
            .ty
            .clone()
    }

    #[test]
    fn weak_goes_only_before_c_or_null_as_written() {
        let ok = |ty: &str| written_weakable(&field_ty(&format!("class A {{ p: {ty} = null; }}")));
        assert!(ok("A | null"));
        assert!(!ok("(A | null)"));
        assert!(!ok("null | A"));
        assert!(!ok("A | undefined"));
        assert!(!ok("A | B | null"));
        assert!(!ok("Up"));
    }

    #[test]
    fn names_as_declared() {
        assert_eq!(short("a::Node"), "Node");
        assert_eq!(short("std/prelude/map::Map"), "Map");
        assert_eq!(short("Node"), "Node");
        assert_eq!(display("class std/prelude/map::Map"), "`Map`");
    }
}
