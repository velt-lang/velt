//! Debug descriptions of source variables (vir/debug.rs, `LowerOptions::debug_info`): the debug
//! type of each concrete HIR type, in terms of the layouts lowering builds for it (layout.rs),
//! and the `LocalDebug` of each VIR local that holds a source variable.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;
use velt_sema::hir::{self, AdtKind, FloatTy, FnDef, TyId, TyKind};

use super::record::{self, Say as _};
use super::{ice, Cx, FnLower};
use crate::vir::{DebugField, DebugKind, DebugTy, DebugTyId, DebugVariant, LocalDebug, SrcLoc, Ty};

/// The longest type name written inside another's (`Cx::part_name`), in bytes.
const LONG_NAME: usize = 200;

/// The debug types of a program being lowered (`Program::debug_types`).
#[derive(Default)]
pub(super) struct DebugTypes {
    pub(super) types: Vec<DebugTy>,
    memo: FxHashMap<TyId, DebugTyId>,
    /// Source names by type, and the types being named (a structural type that contains
    /// itself, `interface Item { children: Item[] }`, is spelled once).
    names: FxHashMap<TyId, String>,
    naming: FxHashSet<TyId>,
}

impl DebugTypes {
    /// The type each describes.
    pub(super) fn keys(&self) -> FxHashMap<DebugTyId, TyId> {
        self.memo.iter().map(|(t, id)| (*id, *t)).collect()
    }
}

impl Cx<'_> {
    /// The debug type of the concrete type `t`, described on first use.
    pub(super) fn debug_ty(&mut self, t: TyId) -> DebugTyId {
        record::named("debug_type", || t.say());
        let d = self.debug_types();
        if let Some(&id) = d.memo.get(&t) {
            return id;
        }
        let _apart = record::apart();
        let d = self.debug_types();
        // Registered before its parts, so a type reached again through itself (a class with a
        // field of its own type) refers to this entry.
        let id = DebugTyId(d.types.len() as u32);
        d.types.push(DebugTy {
            key: 0,
            name: String::new(),
            kind: DebugKind::Opaque(Ty::Unit),
        });
        d.memo.insert(t, id);
        let key = crate::fingerprint::fingerprint(&self.type_key(t));
        // A type built from a placeholder (shape/): what shared code knows of it, its words,
        // named after its layout; the frame's `$types` names the concrete types.
        if self.mentions_ph(t) {
            let vt = self.ty(t);
            let name = match vt {
                Ty::Agg(a) => {
                    let l = &self.aggs[a.0 as usize];
                    format!("~agg({}, {})", l.size, l.align)
                }
                v => format!("~{v}"),
            };
            self.debug_types().types[id.0 as usize] = DebugTy {
                key,
                name,
                kind: DebugKind::Opaque(vt),
            };
            return id;
        }
        let name = self.debug_name(t);
        let kind = self.debug_kind(t);
        self.debug_types().types[id.0 as usize] = DebugTy { key, name, kind };
        id
    }

    /// A debug type not made from a HIR type (shape/glue.rs `describe_dict`).
    pub(super) fn add_debug_ty(&mut self, t: DebugTy) -> DebugTyId {
        let d = self.debug_types();
        d.types.push(t);
        DebugTyId(d.types.len() as u32 - 1)
    }

    fn debug_types(&mut self) -> &mut DebugTypes {
        self.debug
            .as_mut()
            .unwrap_or_else(|| ice("debug type requested without debug info"))
    }

    fn debug_kind(&mut self, t: TyId) -> DebugKind {
        match self.kind(t) {
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool => DebugKind::Scalar(self.ty(t)),
            TyKind::Str => DebugKind::Str,
            _ if self.boxed(t) => DebugKind::Opaque(Ty::Ptr),
            TyKind::Adt(d, _) => match self.hir.def(d) {
                hir::Def::Adt(a) => {
                    let names: Vec<String> = a.fields.iter().map(|f| f.name.clone()).collect();
                    let tys = self.adt_field_tys(t);
                    let fields = self.debug_fields(t, names, tys);
                    if a.kind == AdtKind::Class {
                        DebugKind::Class {
                            obj: self.obj_agg(t),
                            fields,
                        }
                    } else {
                        DebugKind::Struct {
                            agg: self.value_agg(t),
                            fields,
                        }
                    }
                }
                hir::Def::Enum(e) if self.is_c_like_enum(d) => DebugKind::Enum {
                    members: e
                        .variants
                        .iter()
                        .enumerate()
                        .map(|(i, v)| match v.str_value {
                            Some(_) => (v.name.clone(), i as i64),
                            None => (v.name.clone(), v.discriminant),
                        })
                        .collect(),
                },
                hir::Def::Enum(e) if e.is_union => {
                    // A union's variants are its members, named as written.
                    let n = e.variants.len() as u32;
                    let names = (0..n)
                        .map(|v| {
                            let member = self.variant_tys(t, v)[0];
                            self.debug_name(member)
                        })
                        .collect();
                    self.debug_tagged(t, names)
                }
                hir::Def::Enum(e) => {
                    let names = e.variants.iter().map(|v| v.name.clone()).collect();
                    self.debug_tagged(t, names)
                }
                _ => DebugKind::Opaque(self.ty(t)),
            },
            TyKind::Result(..) => self.debug_tagged(t, vec!["Ok".into(), "Err".into()]),
            TyKind::Tuple(es) => {
                let names = (0..es.len()).map(|i| i.to_string()).collect();
                let fields = self.debug_fields(t, names, es);
                DebugKind::Struct {
                    agg: self.value_agg(t),
                    fields,
                }
            }
            TyKind::Option(inner, _) => DebugKind::Option {
                repr: self.ty(t),
                inner: self.debug_ty(inner),
            },
            TyKind::Array(e) => DebugKind::Array {
                elem: self.debug_ty(e),
            },
            TyKind::Shared(e) => DebugKind::Shared {
                boxed: self.shared_box(e),
                inner: self.debug_ty(e),
            },
            _ => DebugKind::Opaque(self.ty(t)),
        }
    }

    /// The stored fields (not `void` ones) of struct / class / tuple `t`, named `names`.
    fn debug_fields(&mut self, t: TyId, names: Vec<String>, tys: Vec<TyId>) -> Vec<DebugField> {
        let mut fields = vec![];
        for (i, (name, ft)) in names.into_iter().zip(tys).enumerate() {
            if !self.is_unit(ft) {
                fields.push(DebugField {
                    name,
                    index: self.vir_field(t, i as u32),
                    ty: self.debug_ty(ft),
                });
            }
        }
        fields
    }

    /// An enum with payloads, union or result: variant `i`'s payloads follow the tag in its
    /// view (layout.rs `variant_views`). A union's single payload is shown as `value`.
    fn debug_tagged(&mut self, t: TyId, names: Vec<String>) -> DebugKind {
        let agg = self.value_agg(t);
        let union = self.is_union(t);
        let mut variants = vec![];
        for (v, name) in names.into_iter().enumerate() {
            let view = self.view(t, v as u32);
            let mut fields = vec![];
            for (k, p) in self.variant_tys(t, v as u32).into_iter().enumerate() {
                if self.is_unit(p) {
                    continue;
                }
                fields.push(DebugField {
                    name: if union { "value".into() } else { k.to_string() },
                    index: fields.len() as u32 + 1,
                    ty: self.debug_ty(p),
                });
            }
            variants.push(DebugVariant { name, view, fields });
        }
        DebugKind::Tagged { agg, variants }
    }

    /// `t` as written in source: `number`, `Point`, `Box<string>`, `number[]`, `T | null`. A
    /// type reached again inside its own name is `{ … }` (an object type) or its short name.
    fn debug_name(&mut self, t: TyId) -> String {
        if let Some(name) = self.debug_types().names.get(&t) {
            return name.clone();
        }
        if !self.debug_types().naming.insert(t) {
            return match self.kind(t) {
                TyKind::Adt(d, _) if matches!(self.hir.def(d), hir::Def::Adt(a) if a.kind == AdtKind::Anon) => {
                    "{ … }".into()
                }
                _ => self.type_name(t),
            };
        }
        let name = self.spell(t);
        let d = self.debug_types();
        d.naming.remove(&t);
        d.names.insert(t, name.clone());
        name
    }

    /// The name of `t` inside another type's: `…` for a long one, which would repeat there what
    /// it holds, and what that holds, at every mention (#5597).
    fn part_name(&mut self, t: TyId) -> String {
        let name = self.debug_name(t);
        if name.len() <= LONG_NAME {
            return name;
        }
        match self.kind(t) {
            TyKind::Adt(d, _) if matches!(self.hir.def(d), hir::Def::Adt(a) if a.kind == AdtKind::Anon) => {
                "{ … }".into()
            }
            _ => "…".into(),
        }
    }

    /// [`debug_name`](Self::debug_name) of a type not being named yet.
    fn spell(&mut self, t: TyId) -> String {
        match self.kind(t) {
            TyKind::Int(i) => super::keys::int_key(i).into(),
            TyKind::Float(FloatTy::F64) => "number".into(),
            TyKind::Float(FloatTy::F32) => "f32".into(),
            TyKind::Bool => "boolean".into(),
            TyKind::Str => "string".into(),
            TyKind::Simd(s) => s.name().into(),
            TyKind::Unit => "void".into(),
            TyKind::Never => "never".into(),
            TyKind::Array(e) => {
                let elem = self.part_name(e);
                let grouped = matches!(self.kind(e), TyKind::Option(..)) || self.is_union(e);
                match grouped {
                    true => format!("({elem})[]"),
                    false => format!("{elem}[]"),
                }
            }
            TyKind::Map(k, v) => self.debug_name_args("Map".into(), &[k, v]),
            TyKind::Tuple(es) => format!("[{}]", self.debug_names(&es, ", ")),
            TyKind::Option(x, n) => format!("{}{}", self.part_name(x), n.suffix()),
            TyKind::Result(a, b) => self.debug_name_args("Result".into(), &[a, b]),
            TyKind::Promise(x, _) => self.debug_name_args("Promise".into(), &[x]),
            TyKind::Shared(x) => self.debug_name_args("shared".into(), &[x]),
            TyKind::FnPtr { .. } | TyKind::Closure(_) => "function".into(),
            TyKind::Adt(d, args) => match self.hir.def(d) {
                hir::Def::Enum(e) if e.is_union => {
                    let n = e.variants.len() as u32;
                    let members: Vec<TyId> = (0..n).map(|v| self.variant_tys(t, v)[0]).collect();
                    self.debug_names(&members, " | ")
                }
                hir::Def::Adt(a) if a.kind == AdtKind::Anon => {
                    let names: Vec<String> = a.fields.iter().map(|f| f.name.clone()).collect();
                    let tys = self.adt_field_tys(t);
                    let fs: Vec<String> = names
                        .into_iter()
                        .zip(tys)
                        .map(|(n, ft)| format!("{n}: {}", self.part_name(ft)))
                        .collect();
                    format!("{{ {} }}", fs.join("; "))
                }
                _ => {
                    let name = self.type_name(t);
                    self.debug_name_args(name, &args)
                }
            },
            TyKind::Dyn(_, args) => {
                let name = self.type_name(t);
                self.debug_name_args(name, &args)
            }
            _ => self.type_key(t),
        }
    }

    fn debug_names(&mut self, ts: &[TyId], sep: &str) -> String {
        let names: Vec<String> = ts.iter().map(|&a| self.part_name(a)).collect();
        names.join(sep)
    }

    /// `name<args>`, or `name` without type arguments.
    fn debug_name_args(&mut self, name: String, args: &[TyId]) -> String {
        match args {
            [] => name,
            _ => format!("{name}<{}>", self.debug_names(args, ", ")),
        }
    }
}

impl Cx<'_> {
    /// Whether the variables of code at `span` are described. Std's aren't, unless
    /// `LowerOptions::debug_std` asks: they are most of a program's, and people debug their own
    /// code and their packages'.
    fn describes_variables(&self, span: Span) -> bool {
        self.debug.is_some()
            && (self.debug_std || !self.locs.as_ref().is_some_and(|m| m.is_std(span)))
    }
}

impl FnLower<'_, '_> {
    /// With debug info, record where block `b` ends for the variables its statements declare
    /// (`LocalDebug::end`): `let` and destructuring bindings, and the bindings of a `for … of`
    /// or a `catch`, which end with their own body. In the function's own block (`body`) the
    /// `let`s last to the end of the function, which needs no end. The blocks its statements
    /// hold (of an `if`, a loop, a `try`, a `switch`'s cases, a nested block) are recorded with
    /// it, whether or not
    /// they are lowered: a block lowering leaves out (a branch of a condition known when
    /// compiling, code after a `return`) still declares its variables, and one left without an
    /// end would be in scope to the end of the function, across the blocks around it.
    pub(super) fn note_scope_ends(&mut self, b: &hir::Block, body: bool) {
        if !self.cx.describes_variables(b.span) {
            return;
        }
        let Some(locs) = self.cx.locs.as_ref() else {
            return;
        };
        let end_of = |span: Span| locs.loc(Span::new(span.file, span.hi, span.hi));
        let mut found: Vec<(hir::LocalId, Span)> = vec![];
        scoped_bindings(b, body, &mut found);
        let ends: Vec<(hir::LocalId, SrcLoc)> = found
            .into_iter()
            .filter_map(|(l, span)| Some((l, end_of(span)?)))
            .collect();
        self.scope_ends.extend(ends);
    }

    /// Describe the locals that hold `f`'s source variables (with `LowerOptions::debug_info`):
    /// params, captures and named locals, as they are bound once the prologue is done. Locals
    /// sema made up (`#arg0`, `<nullish>`: names no identifier starts with) stay undescribed.
    pub(super) fn describe_locals(&mut self, f: &FnDef, params: usize) {
        if !self.cx.describes_variables(f.span) {
            return;
        }
        for (i, ld) in f.body.locals.iter().enumerate() {
            let info = &self.info[i];
            let (Some(local), ty, by_ref) = (info.vir, info.ty, info.indirect) else {
                continue;
            };
            if !ld
                .name
                .starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '$')
            {
                continue;
            }
            // A capture is in scope in the whole closure: it is declared where the closure starts
            // (its own local is spanned at its first use, #983).
            let span = if i < f.captures.len() {
                f.span
            } else {
                ld.span
            };
            let Some(decl) = self.cx.locs.as_ref().and_then(|m| m.loc(span)) else {
                continue;
            };
            let debug = LocalDebug {
                decl,
                end: self.scope_ends.get(&hir::LocalId(i as u32)).copied(),
                ty: self.cx.debug_ty(ty),
                by_ref,
                // A closure's captures come first among its params; they are not its params.
                param: (f.captures.len()..params).contains(&i),
            };
            self.locals[local.0 as usize].debug = Some(Box::new(debug));
        }
    }
}

/// The variables the statements of `b` declare, each with the span of the block it ends with,
/// and those of the blocks its statements hold (`FnLower::note_scope_ends`). The `let`s of the
/// function's own block (`body`) are left out: they last to its end.
fn scoped_bindings(b: &hir::Block, body: bool, found: &mut Vec<(hir::LocalId, Span)>) {
    for s in &b.stmts {
        match &s.kind {
            hir::StmtKind::Let { .. } | hir::StmtKind::LetPat { .. } if body => {}
            hir::StmtKind::Let { local, .. } => found.push((*local, b.span)),
            hir::StmtKind::LetPat { pat, .. } => {
                pat_locals(pat, &mut |l| found.push((l, b.span)));
            }
            hir::StmtKind::ForOf {
                binding,
                body: inner,
                ..
            } => {
                pat_locals(binding, &mut |l| found.push((l, inner.span)));
                scoped_bindings(inner, false, found);
            }
            hir::StmtKind::Try {
                body: tried,
                catch,
                finally,
            } => {
                scoped_bindings(tried, false, found);
                if let Some((binding, handler)) = catch {
                    if let Some(l) = binding {
                        found.push((*l, handler.span));
                    }
                    scoped_bindings(handler, false, found);
                }
                if let Some(f) = finally {
                    scoped_bindings(f, false, found);
                }
            }
            hir::StmtKind::If { then, els, .. } => {
                scoped_bindings(then, false, found);
                if let Some(e) = els {
                    scoped_bindings(e, false, found);
                }
            }
            hir::StmtKind::While { body: inner, .. } => scoped_bindings(inner, false, found),
            hir::StmtKind::Block(inner) => scoped_bindings(inner, false, found),
            hir::StmtKind::Expr(e) => held_blocks(e, found),
            _ => {}
        }
    }
}

/// The blocks an expression in statement position holds, for [`scoped_bindings`]: a `switch`
/// without fallthrough is a `Match` whose arms are blocks (hir_encodings.md "switch"; with a
/// `break` in every case, inside a `While`), and a block may stand as an expression. A
/// closure's blocks are not among them: they are another function's, with locals of its own.
fn held_blocks(e: &hir::Expr, found: &mut Vec<(hir::LocalId, Span)>) {
    match &e.kind {
        hir::ExprKind::Block(b) => scoped_bindings(b, false, found),
        hir::ExprKind::Match { arms, .. } => {
            for arm in arms {
                held_blocks(&arm.body, found);
            }
        }
        _ => {}
    }
}

/// Every local `p` binds.
fn pat_locals(p: &hir::Pat, f: &mut dyn FnMut(hir::LocalId)) {
    use hir::PatKind as P;
    match &p.kind {
        P::Binding(l, _) => f(*l),
        P::Variant { args: ps, .. } | P::Tuple(ps) | P::Or(ps) => {
            ps.iter().for_each(|p| pat_locals(p, f));
        }
        P::Adt { fields } => fields.iter().for_each(|(_, p)| pat_locals(p, f)),
        P::Array { elems, rest } => {
            elems.iter().for_each(|p| pat_locals(p, f));
            if let Some(l) = rest {
                f(*l);
            }
        }
        P::Some(p) => pat_locals(p, f),
        P::Wildcard | P::Lit(_) | P::None | P::InstanceOf(_) => {}
    }
}
