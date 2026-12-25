//! `return null`, a pixel that gets no colour: `discard` there. On the processor the function ends.
//! On the graphics card the pixel may have to go on, as one beside it takes the level of a texture
//! from it (`Texture2D.sample`, [`crate::gpu::level`]), and nothing it does counts any more. So where
//! a texture is read so behind it, the `return` is left out, up to the last such line; everywhere
//! else, and where a loop comes in between, whose end may rest on what was asked before it, it stays.

use super::{Builder, Reported, R};
use crate::gpu::ir::{
    self, visit_stmts, Expr, FuncId, Lit, Place, Program, Stmt, StmtKind, TextureOp, Ty, VarId,
};
use crate::hir::{self, ExprKind as H, Lit as HirLit, Nothing, TyId, TyKind};

impl Builder<'_, '_> {
    /// What a function returns that gives `t`, a colour or `null`: only the marked one may, whose
    /// result nobody reads there.
    pub(super) fn color_of(&self, t: TyId) -> Option<TyId> {
        match self.cx.ty.kind(t) {
            TyKind::Option(color, Nothing::Null) if self.frames.len() == 1 => Some(*color),
            _ => None,
        }
    }

    /// Is `t` a value the graphics card has, or `undefined`?
    pub(super) fn gives_undefined(&mut self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Option(color, n) if n.has_undefined() => {
                let color = *color;
                self.plain_ty(color).is_some()
            }
            _ => false,
        }
    }

    /// `return e` in a function whose result may be `null`.
    pub(super) fn return_color(&mut self, e: &hir::Expr) -> R<()> {
        match &e.kind {
            H::Lit(HirLit::Null) => {
                self.f.discards = true;
                self.emit(StmtKind::Discard { leaves: true });
            }
            H::WrapSome(x) => {
                let x = self.expr(x)?.e;
                self.emit(StmtKind::Return(Some(x)));
            }
            H::If { cond, then, els } => {
                let cond = self.expr(cond);
                let then = self.apart(|s| s.return_color(then));
                let els = self.apart(|s| s.return_color(els));
                self.emit(StmtKind::If(cond?.e, then?.0, els?.0));
            }
            _ => {
                self.expr(e)?;
                return Err(Reported);
            }
        }
        Ok(())
    }
}

/// Leaves the `return` behind each `discard` of the marked function `root` out that ends a pixel
/// others need.
pub(super) fn keep_pixels(program: &mut Program, root: FuncId) {
    let mut body = std::mem::take(&mut program.funcs[root.0].body);
    let facts = Facts::of(program);
    let last = body.iter().rposition(|s| facts.of_stmt(s).reads);
    let Some(last) = last.filter(|_| go_on(&mut body, After::Nothing, true, &facts)) else {
        program.funcs[root.0].body = body;
        return;
    };
    // What is behind the last read is for the others only, and a loop there may never end for it.
    if body[last + 1..].iter().any(|s| facts.of_stmt(s).loops) {
        let f = &mut program.funcs[root.0];
        f.vars.push(ir::Var {
            name: "gone".into(),
            ty: Ty::Bool,
            mutable: true,
            len: None,
            form: None,
        });
        let gone = VarId(f.vars.len() - 1);
        let mut at = f.span;
        note(&mut body, gone, &mut at);
        let leave = Stmt {
            kind: StmtKind::Discard { leaves: true },
            span: at,
        };
        let leave = StmtKind::If(Expr::Var(gone), vec![leave], vec![]);
        body.insert(
            last + 1,
            Stmt {
                kind: leave,
                span: at,
            },
        );
        let no = Some(Expr::Lit(Lit::Bool(false)));
        body.insert(
            0,
            Stmt {
                kind: StmtKind::Let(gone, no),
                span: at,
            },
        );
    }
    program.funcs[root.0].body = body;
}

/// What a statement does, itself or in a function it calls.
#[derive(Clone, Copy, Default)]
struct Does {
    /// Reads a texture without a level.
    reads: bool,
    loops: bool,
}

/// The same for each function.
struct Facts(Vec<Does>);

impl Facts {
    fn of(program: &Program) -> Facts {
        let mut facts = Facts(vec![]);
        // Each is behind those it calls.
        for f in &program.funcs {
            let does = facts.of_stmts(&f.body);
            facts.0.push(does);
        }
        facts
    }

    fn of_stmts(&self, stmts: &[Stmt]) -> Does {
        struct Look<'f>(&'f Facts, Does);
        impl Look<'_> {
            fn call(&mut self, f: FuncId) {
                let does = self.0 .0.get(f.0).copied().unwrap_or_default();
                self.1.reads |= does.reads;
                self.1.loops |= does.loops;
            }
        }
        impl ir::Visit for Look<'_> {
            fn stmt(&mut self, s: &Stmt) {
                match &s.kind {
                    StmtKind::Loop(_) => self.1.loops = true,
                    StmtKind::Call(f, _) => self.call(*f),
                    _ => {}
                }
            }
            fn expr(&mut self, e: &Expr) {
                match e {
                    Expr::Texture(TextureOp::Sample, ..) => self.1.reads = true,
                    Expr::Call(f, _) => self.call(*f),
                    _ => {}
                }
            }
        }
        let mut look = Look(self, Does::default());
        visit_stmts(stmts, &mut look);
        look.1
    }

    fn of_stmt(&self, s: &Stmt) -> Does {
        self.of_stmts(std::slice::from_ref(s))
    }
}

/// What comes behind a line.
#[derive(Clone, Copy, PartialEq)]
enum After {
    /// No read that needs the pixel.
    Nothing,
    Reads,
    /// One, and a loop that the pixel would have to go through.
    Loops,
}

/// Lets the pixels that `stmts` discard go on where a read follows; true when one does. `top`: they
/// are the function's own, where a loop behind the last read is left out for them.
fn go_on(stmts: &mut [Stmt], mut after: After, top: bool, facts: &Facts) -> bool {
    let mut any = false;
    let ends = stmts.len();
    for (k, s) in stmts.iter_mut().enumerate().rev() {
        let does = facts.of_stmt(s);
        match &mut s.kind {
            StmtKind::Discard { leaves } if after == After::Reads && k + 1 == ends => {
                *leaves = false;
                any = true;
            }
            StmtKind::If(_, a, b) => {
                any |= go_on(a, after, false, facts);
                any |= go_on(b, after, false, facts);
            }
            _ => {}
        }
        after = match after {
            After::Nothing if does.loops && (does.reads || !top) => After::Loops,
            After::Reads if does.loops => After::Loops,
            After::Nothing if does.reads => After::Reads,
            _ => after,
        };
    }
    any
}

/// Puts `gone = true` behind each `discard` that goes on; `at` becomes the place of the first.
fn note(stmts: &mut Vec<Stmt>, gone: VarId, at: &mut velt_common::Span) {
    for s in stmts.iter_mut().rev() {
        if let StmtKind::If(_, a, b) = &mut s.kind {
            note(b, gone, at);
            note(a, gone, at);
        }
    }
    let Some(last) = stmts.last() else {
        return;
    };
    if matches!(last.kind, StmtKind::Discard { leaves: false }) {
        *at = last.span;
        let yes = Expr::Lit(Lit::Bool(true));
        let span = last.span;
        stmts.push(Stmt {
            kind: StmtKind::Assign(Place::Var(gone), None, yes),
            span,
        });
    }
}
