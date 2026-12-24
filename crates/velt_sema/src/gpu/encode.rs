//! What a call of `gpuCode` gives, as text for velt/gpu's `gpuCodeOf` (std/gpu/code.velt, which
//! describes the parts), and that text put into the finished program.

use rustc_hash::FxHashMap;

use super::build::Root;
use super::ir::{Buffer, Item, Program, Ty};
use super::names::{self, ProgramNames};
use super::target::Names;
use super::wgsl::Wgsl;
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
    calls: &[DefId],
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
    let names = names::name_all(program, &Wgsl, &named);
    let mut done: FxHashMap<DefId, Printed> = FxHashMap::default();
    for d in calls {
        if let Some(r) = roots.iter().find(|r| r.def == *d) {
            done.entry(*d)
                .or_insert_with(|| print_root(cx, program, r, &names));
        }
    }
    (calls.iter())
        .map(|d| done.get(d).cloned().unwrap_or_default())
        .collect()
}

fn print_root(cx: &Ctx, program: &Program, root: &Root, names: &ProgramNames) -> Printed {
    let item = Item::Func(root.func);
    let f = &program.funcs[root.func.0];
    let written = names::written(program, item);
    let vars = names::var_names(f, &Wgsl);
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
        Some((run, count)) => parts.extend([
            f.vars[run.0].name.clone(),
            vars[run.0].clone(),
            count.to_string(),
        ]),
        None => parts.extend([String::new(), String::new(), String::new()]),
    }
    let mut buffers = vec![];
    for (param, p) in (0u32..).zip(params) {
        parts.push(p.name.clone());
        if matches!(cx.ty.kind(p.ty), TyKind::Array(_)) {
            let b = Buffer {
                root: root.def,
                param,
            };
            // Written or read, and the elements for each run.
            let mode = if written.contains(&b) { "w" } else { "r" };
            let mode = format!("{mode}{}", root.per_run.get(&param).unwrap_or(&0));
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
            let mode = if index { "i" } else { "" };
            parts.extend([symbol, "value".into(), mode.into()]);
            parts.push(ty_text(v.ty, program, names));
        }
    }
    let mut places = vec![];
    for i in names::used_by_root(program, item, &buffers) {
        let text = names::print(program, &Wgsl, i, names);
        let name = match i {
            // The name in the text is the only one there is.
            Item::Memory(_) | Item::Load(_) | Item::Store(_) => &names.item(i),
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
        // `gpuCode` takes no function that returns one ([`super::site`]).
        Ty::Struct(_) => "",
        Ty::Vec(2) => "vec2<f32>",
        Ty::Vec(3) => "vec3<f32>",
        Ty::Vec(_) => "vec4<f32>",
    }
}

/// Between the words of a type: a number's name, or for a struct its name in the text and the one in
/// memory, the number of its fields, and for each its name in Velt and its type.
const WORD: char = '\u{2}';

fn ty_text(t: Ty, program: &Program, names: &ProgramNames) -> String {
    let s = match t {
        Ty::Struct(s) => s,
        // As a struct, with the name it has in memory before the number of its fields.
        Ty::Vec(n) => {
            let fields = ["x", "y", "z", "w"].iter().take(n.into());
            let fields: String = fields.map(|f| format!("{WORD}{f}{WORD}f32")).collect();
            let memory = names.item(Item::Memory(n));
            return format!("{}{WORD}{memory}{WORD}{n}{fields}", ty_name(t));
        }
        _ => return ty_name(t).into(),
    };
    let fields = &program.structs[s.0].fields;
    let name = names.item(Item::Struct(s));
    let mut out = format!("{name}{WORD}{name}{WORD}{}", fields.len());
    for (name, t) in fields {
        out.push(WORD);
        out.push_str(name);
        out.push(WORD);
        out.push_str(&ty_text(*t, program, names));
    }
    out
}

/// Puts what the calls of `gpuCode` give into the calls of `gpuCodeOf` (`made`) that stand for
/// them.
pub(crate) fn fill(p: &mut hir::Program, made: Option<DefId>, printed: &[Printed]) {
    let Some(made) = made.filter(|_| !printed.is_empty()) else {
        return;
    };
    let mut v = Fill { made, printed };
    for d in &mut p.defs {
        match d {
            Def::Fn(f) => visit::block(&mut f.body.block, &mut v),
            Def::Global(g) => visit::expr(&mut g.init, &mut v),
            _ => {}
        }
    }
}

struct Fill<'p> {
    made: DefId,
    printed: &'p [Printed],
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
