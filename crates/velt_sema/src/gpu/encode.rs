//! What a call of `gpuCode` gives, as text for velt/gpu's `gpuCodeOf` (std/gpu/code.velt, which
//! describes the parts), and that text put into the finished program.

use std::hash::{Hash, Hasher};

use rustc_hash::FxHashMap;
use velt_common::FileId;

use super::build::Root;
use super::ir::{Buffer, Form, Handle, Item, Program, Ty, VarId};
use super::names::{self, ProgramNames};
use super::target::Names;
use super::wgsl::{Wgsl, CHECK};
use super::Printed;
use crate::ctx::Ctx;
use crate::hir::{self, Callee, Def, DefId, ExprKind as H, Intrinsic, TyKind};
use crate::visit::{self, VisitMut};

/// Between two parts: no name or text holds it.
const PART: char = '\u{1}';

/// What `gpuCode` gives for each of `calls`, a marked function (empty for one with errors).
pub(super) fn print_calls(
    cx: &Ctx,
    program: &Program,
    roots: &[Root],
    calls: &[(DefId, bool)],
) -> Vec<Printed> {
    if calls.is_empty() {
        return vec![];
    }
    let named: Vec<_> = (roots.iter())
        .map(|r| {
            let params = cx.fn_info(r.def).params.iter().map(|p| p.name.clone());
            (r.def, r.func, params.collect())
        })
        .collect();
    let mut done: FxHashMap<(DefId, bool), Printed> = FxHashMap::default();
    for checked in [false, true] {
        let wgsl = Wgsl { checked };
        let of: Vec<_> = calls.iter().filter(|c| c.1 == checked).collect();
        if of.is_empty() {
            continue;
        }
        // A checked text is another one, with names of its own.
        let names = names::name_all(program, &wgsl, &named);
        for call in of {
            if let Some(r) = roots.iter().find(|r| r.def == call.0) {
                done.entry(*call)
                    .or_insert_with(|| print_root(cx, program, r, &names, &wgsl));
            }
        }
    }
    (calls.iter())
        .map(|c| done.get(c).cloned().unwrap_or_default())
        .collect()
}

fn print_root(
    cx: &Ctx,
    program: &Program,
    root: &Root,
    names: &ProgramNames,
    wgsl: &Wgsl,
) -> Printed {
    let item = Item::Func(root.func);
    let f = &program.funcs[root.func.0];
    let written = names::written(program, item);
    let measured = names::measured(program, item);
    let vars = names::var_names(f, wgsl);
    let mut values = f.vars.iter().zip(&vars).take(f.params);
    let params = &cx.fn_info(root.def).params;
    let mut parts: Vec<String> = vec![
        "wgsl".into(),
        f.name.clone(),
        names.item(item),
        f.ret.map_or(String::new(), |t| ty_text(t, program, names)),
        params.len().to_string(),
    ];
    // The loop the runs are made of: its variable, and the parameter that counts them.
    match root.split {
        Some(runs) => {
            let named = |v: Option<VarId>| v.map_or(String::new(), |v| vars[v.0].clone());
            parts.extend([
                f.vars[runs.number.0].name.clone(),
                vars[runs.number.0].clone(),
                runs.count.to_string(),
                named(runs.row),
                named(runs.layer),
            ]);
        }
        None => parts.extend(vec![String::new(); 5]),
    }
    let pixels = match (&root.pixel_only, root.discards) {
        (_, true) => "pd",
        (Some(_), false) => "p",
        (None, false) => "",
    };
    let checked = if wgsl.checked { "c" } else { "" };
    parts.push(format!("{pixels}{checked}"));
    let mut number = 0..;
    let mut buffers = vec![];
    for (param, p) in (0u32..).zip(params) {
        parts.push(p.name.clone());
        let b = Buffer {
            root: root.def,
            param,
        };
        if let Some(handle) = program.handles.get(&b) {
            let (kind, mode, ty) = match handle {
                Handle::Texture2d => ("texture", "r", "texture_2d<f32>"),
                // The format is the library's.
                Handle::Writable2d => ("texture", "w", "texture_storage_2d<{format}, write>"),
                Handle::Texture2dArray => ("texture", "r", "texture_2d_array<f32>"),
                Handle::Writable2dArray => {
                    ("texture", "w", "texture_storage_2d_array<{format}, write>")
                }
                Handle::Cube => ("texture", "r", "texture_cube<f32>"),
                Handle::Depth2d => ("texture", "r", "texture_depth_2d"),
                Handle::DepthSamples2d => ("texture", "r", "texture_depth_multisampled_2d"),
                Handle::Depth2dArray => ("texture", "r", "texture_depth_2d_array"),
                Handle::Sampler => ("sampler", "r", "sampler"),
                Handle::CompareSampler => ("sampler", "r", "sampler_comparison"),
            };
            parts.extend([names.buffer(b), kind.into(), mode.into(), ty.into()]);
        } else if matches!(cx.ty.kind(p.ty), TyKind::Array(_)) {
            // Written or read, and the elements for each run.
            let mode = if written.contains(&b) { "w" } else { "r" };
            let length = match wgsl.checked || measured.contains(&b) {
                true => "l",
                false => "",
            };
            let mode = format!("{mode}{length}{}", root.per_run.get(&param).unwrap_or(&0));
            parts.extend([names.buffer(b), "buffer".into(), mode]);
            let ty = program.buffers.get(&b).copied().unwrap_or(Ty::U32);
            let ty = ty_text(ty, program, names);
            parts.push(match program.atomic.contains(&b) {
                true => format!("atomic<{ty}>"),
                false => ty,
            });
            buffers.push(b);
        } else if let Some((v, name)) = values.next() {
            let symbol = match v.mutable {
                true => names::param_symbol(name),
                false => name.clone(),
            };
            let index = cx.gpu.indices.contains(&(root.def, param));
            let uniform = root.pixel_only.as_ref();
            let here = number.next().map(VarId);
            let mode = match uniform.is_some_and(|u| u.iter().any(|v| Some(*v) == here)) {
                true => "u",
                false if index => "i",
                false => "",
            };
            parts.extend([symbol, "value".into(), mode.into()]);
            parts.push(ty_text(v.ty, program, names));
        }
    }
    let mut places = vec![];
    if wgsl.checked {
        parts.extend(["velt_at", "velt_at", CHECK].map(String::from));
        places.extend(CHECK.lines().map(|_| f.span));
    }
    for i in names::used_by_root(program, item, &buffers) {
        let text = names::print(program, wgsl, i, names);
        let name = match i {
            // The name in the text is the only one there is.
            Item::Memory(Ty::Struct(s), _)
            | Item::Load(Ty::Struct(s), _)
            | Item::Store(Ty::Struct(s), _) => &program.structs[s.0].name,
            Item::Memory(..) | Item::Load(..) | Item::Store(..) => &names.item(i),
            Item::Struct(s) => &program.structs[s.0].name,
            Item::Const(c) => &program.consts[c.0].name,
            Item::Func(f) => &program.funcs[f.0].name,
        };
        parts.extend([name.clone(), names.item(i), text.text]);
        places.extend(text.lines);
    }
    Printed {
        parts: parts.join(&PART.to_string()),
        places,
    }
}

fn ty_name(t: Ty) -> &'static str {
    match t {
        Ty::F32 => "f32",
        Ty::I32 => "i32",
        Ty::U32 => "u32",
        Ty::Bool => "bool",
        // Described with its fields ([`describe`]).
        Ty::Struct(_) => "",
        Ty::Vec(2) => "vec2<f32>",
        Ty::Vec(3) => "vec3<f32>",
        Ty::Vec(_) => "vec4<f32>",
        Ty::Ints(2) => "vec2<i32>",
        Ty::Ints(3) => "vec3<i32>",
        Ty::Ints(_) => "vec4<i32>",
        // Lies in no memory, and no marked function `gpuCode` takes has one.
        Ty::Bools(_) => "",
        Ty::Mat(3) => "mat3x3<f32>",
        Ty::Mat(_) => "mat4x4<f32>",
    }
}

/// Between the words of a type: a number's name, or for a struct its name in the text and the one in
/// memory, the number of its fields, and for each its name in Velt, the one in the text and its type.
const WORD: char = '\u{2}';

fn ty_text(t: Ty, program: &Program, names: &ProgramNames) -> String {
    let mut out = String::new();
    describe(t, program.in_buffer(t), program, names, &mut out);
    out
}

/// Adds the words of `t`, which lies in memory in `form` or as it is.
fn describe(t: Ty, form: Option<Form>, program: &Program, names: &ProgramNames, out: &mut String) {
    let own = match t {
        Ty::Struct(s) => names.item(Item::Struct(s)),
        _ => ty_name(t).into(),
    };
    out.push_str(&own);
    // Each field's name, its name in the text and its type.
    let part = |f: &str, t| (f.to_string(), f.to_string(), t);
    let fields: Vec<(String, String, Ty)> = match t {
        Ty::Struct(id) => {
            let s = &program.structs[id.0];
            let field =
                |((name, t), k): (&(String, Ty), u32)| (name.clone(), names.field(id, k), *t);
            s.fields.iter().zip(0..).map(field).collect()
        }
        Ty::Mat(n) => {
            let columns = ["c0", "c1", "c2", "c3"].into_iter().take(n.into());
            columns.map(|f| part(f, Ty::Vec(n))).collect()
        }
        Ty::Vec(n) => {
            let parts = ["x", "y", "z", "w"].into_iter().take(n.into());
            parts.map(|f| part(f, Ty::F32)).collect()
        }
        Ty::Ints(n) => {
            let parts = ["x", "y", "z", "w"].into_iter().take(n.into());
            parts.map(|f| part(f, Ty::I32)).collect()
        }
        Ty::F32 | Ty::I32 | Ty::U32 | Ty::Bool | Ty::Bools(_) => return,
    };
    let lies = match form {
        Some(form) => names.item(Item::Memory(t, form)),
        None => own,
    };
    out.push_str(&format!("{WORD}{lies}{WORD}{}", fields.len()));
    for (k, (name, symbol, field)) in fields.into_iter().enumerate() {
        out.push_str(&format!("{WORD}{name}{WORD}{symbol}{WORD}"));
        let within = form.and_then(|form| program.field_form(t, k, field, form));
        describe(field, within, program, names, out);
    }
}

/// Puts what the calls of `gpuCode` give into the calls of `gpuCodeOf` (`made`) that stand for
/// them.
pub(crate) fn fill(p: &mut hir::Program, made: Option<DefId>, printed: &[Printed]) {
    let Some(made) = made.filter(|_| !printed.is_empty()) else {
        return;
    };
    let mut v = Fill {
        made,
        printed,
        texts: None,
    };
    let mut code = vec![];
    for d in &mut p.defs {
        match d {
            Def::Fn(f) => {
                visit::block(&mut f.body.block, &mut v);
                code.extend(v.put(f.span.file));
            }
            Def::Global(g) => {
                visit::expr(&mut g.init, &mut v);
                code.extend(v.put(g.span.file));
            }
            // The initializers of a class's fields.
            Def::Adt(a) => a.inits_mut().for_each(|e| {
                visit::expr(e, &mut v);
                code.extend(v.put(e.span.file));
            }),
            _ => {}
        }
    }
    p.gpu_code = code;
}

struct Fill<'p> {
    made: DefId,
    printed: &'p [Printed],
    /// The hash of what was put into the function or initializer so far.
    texts: Option<std::hash::DefaultHasher>,
}

impl Fill<'_> {
    /// The hash of what was put into the code of `file` since the last call, if anything was.
    fn put(&mut self, file: FileId) -> Option<(FileId, u64)> {
        self.texts.take().map(|texts| (file, texts.finish()))
    }
}

impl VisitMut for Fill<'_> {
    fn expr(&mut self, e: &mut hir::Expr) {
        let H::Call {
            callee: Callee::Def(d, _),
            args,
        } = &mut e.kind
        else {
            return;
        };
        let [parts, places, _] = &mut args[..] else {
            return;
        };
        let H::Lit(hir::Lit::Str(text)) = &mut parts.kind else {
            return;
        };
        let number = text.parse::<usize>().ok().filter(|_| *d == self.made);
        let Some(printed) = number.and_then(|n| self.printed.get(n)) else {
            return;
        };
        text.clone_from(&printed.parts);
        let texts = self.texts.get_or_insert_with(Default::default);
        printed.parts.hash(texts);
        for s in &printed.places {
            (s.file.0, s.lo, s.hi).hash(texts);
        }
        // Lowering knows the lines of files: each place is a constant string it makes.
        let place = |span: &velt_common::Span| hir::Expr {
            kind: H::Call {
                callee: Callee::Intrinsic(Intrinsic::SourceLocation),
                args: vec![],
            },
            ty: parts.ty,
            span: *span,
        };
        places.kind = H::ArrayLit(printed.places.iter().map(place).collect());
    }
}
