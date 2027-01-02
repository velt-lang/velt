//! Turning a checked [`Ctx`] and its recorder into an owned [`Analysis`]: declarations are added
//! as references to themselves, every recorded target becomes a [`DefRef`] (built once per
//! definition), and the module / prelude / nested-item scopes and member tables are captured.

use rustc_hash::FxHashMap;

use velt_common::{FileId, Span};

use super::defref::{Builder, DefRef};
use super::display::Names;
use super::record::{Recorder, Target};
use super::{effects, members, Analysis, JsxTags};
use crate::ctx::{Ctx, Item};
use crate::defs::{DefInfo, FnKind};
use crate::hir::{DefId, TyKind};
use crate::module_destructure::HIDDEN;

pub(super) fn build(mut cx: Ctx) -> Analysis {
    declarations(&mut cx);
    forget_hidden(&mut cx);
    let raw_members = members::collect(&mut cx);
    let mut rec = *cx.ide.take().unwrap_or_default();
    let no_generics = rec
        .params
        .iter()
        .position(Vec::is_empty)
        .unwrap_or_else(|| {
            rec.params.push(vec![]);
            rec.params.len() - 1
        }) as u32;
    let errors = effects::shown_errors(&mut cx, &rec);
    let names = Names::capture(&cx, errors);
    let b = Builder {
        cx: &cx,
        names: &names,
        contexts: &rec.params,
    };
    let mut cache: FxHashMap<Target, Option<DefRef>> = FxHashMap::default();
    let mut resolve = |t: &Target| cache.entry(t.clone()).or_insert_with(|| b.build(t)).clone();
    let refs = rec
        .refs
        .iter()
        .filter(|(s, _)| *s != Span::DUMMY)
        .filter_map(|(s, t)| Some((*s, resolve(t)?)))
        .collect();
    let locals = rec
        .scopes
        .iter()
        .filter_map(|e| Some((e.file, e.lo, e.hi, e.name.clone(), resolve(&e.target)?)))
        .collect();
    let file_of = |m: usize| cx.modules[m].file;
    let nested = cx
        .nested
        .iter()
        .filter_map(|n| {
            let d = resolve(&Target::of_item(n.item))?;
            Some((file_of(n.module), n.lo, n.hi, n.name.clone(), d))
        })
        .collect();
    let module_items = (0..cx.modules.len())
        .map(|m| sorted_items(cx.scopes[m].items.all().iter(), &mut resolve))
        .collect();
    let prelude = sorted_items(cx.prelude.iter(), &mut resolve);
    let files = (0..cx.modules.len()).map(|m| (file_of(m), m)).collect();
    let def_types = def_types(&cx, &rec, no_generics);
    let jsx_tags = jsx_tags(&cx, &names, &mut resolve);
    let jsx_common = jsx_common(&cx, &names, &mut resolve);
    let members = raw_members.finish(&b);
    let effects = effects::capture(&cx, &names, &rec.closures);
    let Recorder { types, params, .. } = rec;
    Analysis {
        diagnostics: {
            let mut diags = std::mem::take(&mut cx.diags);
            crate::error_arguments::merge(&mut diags);
            diags
        },
        late_refused: vec![],
        asked: vec![],
        refs,
        types,
        contexts: params,
        locals,
        nested,
        module_items,
        prelude,
        files,
        def_types,
        jsx_tags,
        jsx_common,
        effects,
        names,
        members,
        type_index: std::sync::OnceLock::new(),
        ref_index: std::sync::OnceLock::new(),
    }
}

/// Per file with a JSX runtime: the fields of its `JSX.IntrinsicElements` (tag, definition,
/// attribute type), sorted by tag.
fn jsx_tags(
    cx: &Ctx,
    names: &Names,
    resolve: &mut impl FnMut(&Target) -> Option<DefRef>,
) -> FxHashMap<FileId, JsxTags> {
    // Built once per runtime (by its `IntrinsicElements` type), shared by its modules.
    let mut by_type: FxHashMap<DefId, JsxTags> = FxHashMap::default();
    let mut out = FxHashMap::default();
    for (&m, provider) in &cx.jsx.providers {
        let Some(p) = provider else { continue };
        let TyKind::Adt(d, _) = cx.ty.kind(p.intrinsics) else {
            continue;
        };
        let Some(adt) = cx.adt(*d) else { continue };
        let tags = by_type.entry(*d).or_insert_with(|| {
            let mut tags: Vec<(String, DefRef, String)> = adt
                .fields
                .iter()
                .enumerate()
                .filter_map(|(i, f)| {
                    let def = resolve(&Target::Field(*d, i as u32))?;
                    let ty = names.show_in(f.ty, &adt.generics.names);
                    Some((f.name.clone(), def, ty))
                })
                .collect();
            tags.sort_by(|a, b| a.0.cmp(&b.0));
            tags.into()
        });
        out.insert(cx.modules[m].file, tags.clone());
    }
    out
}

/// Per file with a JSX runtime that has `JSX.IntrinsicAttributes`: its fields besides `key`
/// (name, definition, type), sorted by name.
fn jsx_common(
    cx: &Ctx,
    names: &Names,
    resolve: &mut impl FnMut(&Target) -> Option<DefRef>,
) -> FxHashMap<FileId, JsxTags> {
    let mut out = FxHashMap::default();
    for (&m, provider) in &cx.jsx.providers {
        let Some(attrs) = provider.as_ref().and_then(|p| p.component_attrs.as_ref()) else {
            continue;
        };
        let TyKind::Adt(d, _) = cx.ty.kind(attrs.ty) else {
            continue;
        };
        let Some(adt) = cx.adt(*d) else { continue };
        let mut fields: Vec<(String, DefRef, String)> = adt
            .fields
            .iter()
            .enumerate()
            .filter(|(_, f)| f.name != "key")
            .filter_map(|(i, f)| {
                let def = resolve(&Target::Field(*d, i as u32))?;
                Some((
                    f.name.clone(),
                    def,
                    names.show_in(f.ty, &adt.generics.names),
                ))
            })
            .collect();
        fields.sort_by(|a, b| a.0.cmp(&b.0));
        out.insert(cx.modules[m].file, fields.into());
    }
    out
}

fn sorted_items<'a>(
    items: impl Iterator<Item = (&'a String, &'a Item)>,
    resolve: &mut impl FnMut(&Target) -> Option<DefRef>,
) -> Vec<(String, DefRef)> {
    // The type meaning of a name that is a value too, and the value of a name exported only
    // as a type (`crate::type_meanings`), are listed by the name itself; uses resolve to them
    // through `refs`.
    let mut out: Vec<(String, DefRef)> = items
        // Nor a constant the check made for a pattern (`crate::module_destructure`).
        .filter(|(n, _)| !crate::type_meanings::is_marked_key(n) && !n.starts_with('<'))
        // Nor a signature of an overloaded function, which is listed itself.
        .filter(|(n, _)| crate::overloads::sig_of(n).is_none())
        .filter_map(|(n, it)| Some((n.clone(), resolve(&Target::of_item(*it))?)))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Types of locals (by declaring identifier), constants, static fields and the fields of
/// non-generic structs, classes, object types and interfaces.
fn def_types(
    cx: &Ctx,
    rec: &Recorder,
    no_generics: u32,
) -> FxHashMap<Span, (crate::hir::TyId, u32)> {
    let mut out = FxHashMap::default();
    // Scope entries cover locals never used by name (such as `this` while typing `this.`).
    let targets = rec.refs.iter().map(|(_, t)| t);
    for t in targets.chain(rec.scopes.iter().map(|e| &e.target)) {
        if let Target::Local(l) = t {
            out.insert(l.decl, (l.ty, l.ctx));
        }
    }
    for d in &cx.info {
        let fields = match d {
            DefInfo::Global(g) => {
                out.insert(g.span, (g.ty, no_generics));
                continue;
            }
            DefInfo::Adt(a) if a.generics.names.is_empty() => &a.fields,
            DefInfo::Iface(x) if x.generics.names.is_empty() => &x.fields,
            _ => continue,
        };
        for f in fields.iter().filter(|f| f.span != Span::DUMMY) {
            out.entry(f.span).or_insert((f.ty, no_generics));
        }
    }
    out
}

/// What the check recorded of a pattern at the top of a module is what it made of it
/// (`crate::module_destructure`): a constant without a name, and in its value the pattern once more, with
/// locals. The names in the pattern are the module's.
fn forget_hidden(cx: &mut Ctx) {
    let hidden = |g: &DefInfo| matches!(g, DefInfo::Global(g) if g.name.starts_with(HIDDEN));
    let found = |cx: &Ctx, is: &dyn Fn(&DefInfo) -> bool| -> Vec<(usize, Span)> {
        let all = cx.info.iter().enumerate().filter(|(_, d)| is(d));
        all.map(|(i, _)| (i, cx.def_spans[i])).collect()
    };
    let patterns = found(cx, &hidden);
    if patterns.is_empty() || cx.ide.is_none() {
        return;
    }
    let inside = |s: Span| {
        let holds = |p: Span| p.file == s.file && p.lo <= s.lo && s.hi <= p.hi;
        patterns.iter().any(|(_, p)| holds(*p))
    };
    let names = found(cx, &|d| matches!(d, DefInfo::Global(_)) && !hidden(d));
    let names: FxHashMap<Span, usize> = (names.into_iter())
        .filter(|(_, s)| inside(*s))
        .map(|(i, s)| (s, i))
        .collect();
    let shown = |at: Option<Span>, t: &Target| match (t, at.and_then(|at| names.get(&at))) {
        (Target::Local(l), name) => name.is_none() && !names.contains_key(&l.decl),
        (Target::Def(d), None) => patterns.iter().all(|(i, _)| *i != d.0 as usize),
        (Target::Def(d), Some(name)) => *name == d.0 as usize,
        (_, name) => name.is_none(),
    };
    // One of its names in its value (`const [f, g] = [() => g(), …]`) is the module's all the same.
    let of_module = |at: Span, t: &Target| match t {
        Target::Local(l) if !names.contains_key(&at) => {
            names.get(&l.decl).map(|i| Target::Def(DefId(*i as u32)))
        }
        _ => None,
    };
    if let Some(r) = &mut cx.ide {
        for (at, t) in &mut r.refs {
            if let Some(def) = of_module(*at, t) {
                *t = def;
            }
        }
        r.refs.retain(|(at, t)| shown(Some(*at), t));
        r.scopes.retain(|e| shown(None, &e.target));
    }
}

/// The later declarations of an interface name the one the check made of them all
/// (`crate::interface_merge`). `modules`: the program before that.
pub(super) fn name_later_parts(cx: &mut Ctx, modules: &[crate::SourceModule]) {
    let mut refs = vec![];
    for (span, m, name) in crate::interface_merge::later_names(modules) {
        let item = cx.scopes.get(m).and_then(|s| s.items.get(&name)).copied();
        refs.extend(item.map(|item| (span, Target::of_item(item))));
    }
    if let Some(r) = &mut cx.ide {
        r.refs.extend(refs);
    }
}

/// Every declaration names itself: items, members, variants, aliases.
fn declarations(cx: &mut Ctx) {
    let mut refs: Vec<(Span, Target)> = vec![];
    for (i, info) in cx.info.iter().enumerate() {
        let d = DefId(i as u32);
        let span = cx.def_spans[i];
        match info {
            // Synthesized methods (forwarders, getters, trampolines) and closures have no name
            // of their own in the source.
            DefInfo::Fn(f) if !f.source.is_some() && f.kind != FnKind::Extern => {}
            DefInfo::Fn(f) => refs.push((f.name_span, Target::Def(d))),
            DefInfo::Adt(a) if a.decl.is_some() => {
                refs.push((span, Target::Def(d)));
                let own = a.own_fields_start;
                for (k, f) in a.fields.iter().enumerate().skip(own) {
                    refs.push((f.span, Target::Field(d, k as u32)));
                }
            }
            DefInfo::Enum(e) => {
                if let Some(decl) = e.decl {
                    refs.push((span, Target::Def(d)));
                    for (k, v) in decl.variants.iter().enumerate() {
                        refs.push((v.name.span, Target::Variant(d, k as u32)));
                    }
                }
            }
            DefInfo::Iface(x) if x.decl.is_some() => {
                refs.push((span, Target::Def(d)));
                let own_fields = x.decl.get().map_or(0, |dd| dd.fields.len());
                for (k, f) in x.fields.iter().enumerate().take(own_fields) {
                    refs.push((f.span, Target::Field(d, k as u32)));
                }
                let own_methods = x.decl.get().map_or(0, |dd| dd.methods.len());
                for k in 0..own_methods.min(x.methods.len()) {
                    refs.push((x.methods[k].span, Target::IfaceMethod(d, k as u32)));
                }
            }
            DefInfo::Global(_) => refs.push((span, Target::Def(d))),
            _ => {}
        }
    }
    for (a, alias) in cx.aliases.iter().enumerate() {
        refs.push((alias.decl.name.span, Target::Alias(a as u32)));
    }
    if let Some(r) = &mut cx.ide {
        r.refs.extend(refs);
    }
}
