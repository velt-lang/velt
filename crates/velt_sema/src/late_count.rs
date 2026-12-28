//! Scratch: where each name that a std module imports is first asked for.
use std::cell::{Cell, RefCell};
use std::fmt::Write as _;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_syntax::{ast, visit};

use crate::ctx::Ctx;

thread_local! {
    pub static STAGE: Cell<u8> = const { Cell::new(0) };
    static SEEN: RefCell<(FxHashSet<(usize, String)>, Vec<String>)> = RefCell::default();
}
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VELT_LATE_COUNT").is_some())
}
pub fn stage(n: u8) {
    if n == 0 {
        SEEN.with_borrow_mut(|s| *s = Default::default());
    }
    STAGE.set(n);
}
pub fn named(cx: &Ctx, module: usize, name: &str) {
    if !on() || !cx.scopes[module].is_std {
        return;
    }
    let new = SEEN.with_borrow_mut(|s| s.0.insert((module, name.to_string())));
    if !new {
        return;
    }
    let std = |d: &crate::hir::DefId| cx.try_fn(*d).is_some_and(|f| cx.scopes[f.module].is_std);
    let c = &cx.checking;
    let outer = c
        .first()
        .map_or("none", |d| if std(d) { "std" } else { "program" });
    let line = format!(
        "E {} {outer} {} {} {name}",
        STAGE.get(),
        c.len(),
        cx.modules[module].path
    );
    SEEN.with_borrow_mut(|s| s.1.push(line));
}
struct Names<'a> {
    at: Vec<(&'a str, velt_common::Span)>,
    bodies: Vec<velt_common::Span>,
}
impl<'a> visit::Visit<'a> for Names<'a> {
    fn function(&mut self, _s: &'a ast::FnSig, b: &'a ast::Block) {
        self.bodies.push(b.span);
    }
    fn expr(&mut self, e: &'a ast::Expr) {
        if let ast::ExprKind::Ident(i) = &e.kind {
            self.at.push((&i.name, e.span));
        }
        if let ast::ExprKind::Arrow { body, .. } = &e.kind {
            self.bodies.push(match body {
                ast::ArrowBody::Expr(x) => x.span,
                ast::ArrowBody::Block(b) => b.span,
            });
        }
    }
    fn ty(&mut self, t: &'a ast::TypeExpr) {
        if let ast::TypeExprKind::Named { path, .. } = &t.kind {
            self.at.push((&path[0].name, t.span));
        }
    }
}
pub fn dump(cx: &Ctx) {
    let Some(out) = std::env::var_os("VELT_LATE_COUNT").filter(|_| on()) else {
        return;
    };
    let mut s = String::new();
    let paths: FxHashMap<&str, usize> = cx
        .modules
        .iter()
        .enumerate()
        .map(|(i, m)| (&*m.path, i))
        .collect();
    for m in cx.modules.iter() {
        let mut names = Names {
            at: vec![],
            bodies: vec![],
        };
        let mut effect = false;
        for it in &m.ast.items {
            if let ast::ItemKind::Extend(_) | ast::ItemKind::Augment(_) = &it.kind {
                effect = true;
            }
            if let ast::ItemKind::Function(f) = &it.kind {
                effect |= velt_syntax::is_script_main(&f.sig.name)
                    || f.sig.name.span.lo == f.sig.name.span.hi;
            }
            if !matches!(it.kind, ast::ItemKind::Import(_)) {
                visit::walk_item(it, &mut names);
            }
        }
        let inside =
            |s: &velt_common::Span| names.bodies.iter().any(|b| b.lo <= s.lo && s.hi <= b.hi);
        let top: FxHashSet<&str> = names
            .at
            .iter()
            .filter(|(_, s)| !inside(s))
            .map(|(n, _)| *n)
            .collect();
        // `extends` and `implements` names come by their types; the exported list is a use.
        let _ = writeln!(
            s,
            "M {} {} 0 {} {}",
            m.is_std as u8,
            m.path,
            effect as u8,
            m.jsx_runtime.is_some() as u8
        );
        for it in &m.ast.items {
            let ast::ItemKind::Import(i) = &it.kind else {
                continue;
            };
            if i.from.is_empty() {
                let l: Vec<&str> = i.names.iter().map(|n| &*n.name.name).collect();
                let _ = writeln!(s, "L {} {}", m.path, l.join(","));
                continue;
            }
            let Some((_, t)) = m.imports.iter().find(|(f, _)| *f == i.from) else {
                let _ = writeln!(s, "U {} {}", m.path, i.from);
                continue;
            };
            let bound = |n: &ast::ImportName| {
                n.alias
                    .as_ref()
                    .map_or(n.name.name.clone(), |a| a.name.clone())
            };
            let mut l: Vec<String> = i.names.iter().map(bound).collect();
            l.extend(i.namespace.iter().map(|n| n.name.clone()));
            let once = l.is_empty() || i.all || l.iter().any(|n| top.contains(&**n));
            let kind = if it.exported {
                "X"
            } else if once {
                "T"
            } else {
                "B"
            };
            let _ = writeln!(
                s,
                "I {} {t} {kind} {} {}",
                m.path,
                paths.contains_key(&**t) as u8,
                l.join(",")
            );
        }
    }
    SEEN.with_borrow(|x| {
        x.1.iter().for_each(|l| {
            let _ = writeln!(s, "{l}");
        })
    });
    std::fs::write(out, s).unwrap();
}
