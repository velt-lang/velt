//! What the check of a program asks of the source of std's functions, told with their unit.
//!
//! A unit keeps no function's body in source (`codec::ast_refs`): its own check read them, and what
//! that made of them is kept. Two questions of a program's check look into the body of another
//! function than the one being checked. Of a function of the unit they are answered here, noted when
//! the unit is finished ([`note`]).

use velt_syntax::ast;
use velt_syntax::visit::{walk_block, walk_fn, Visit};

use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnInfo, FnSource};

/// What a function's source says (`FnInfo::body_facts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BodyFacts {
    /// It mentions `this` or `super`, also in a function it holds.
    pub uses_this: bool,
    /// Its body has an `await`, also `for await` and `await using`, whose disposal is awaited at the
    /// end of its block, and one in a function it holds.
    pub awaits: bool,
}

crate::units::codec::structs! {
    BodyFacts { uses_this, awaits }
}

struct Finder(BodyFacts);

impl<'a> Visit<'a> for Finder {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        self.0.awaits |= matches!(s.kind, ast::StmtKind::ForOf { is_await: true, .. });
    }
    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        self.0.awaits |= v.kind == ast::VarKind::AwaitUsing;
    }
    fn expr(&mut self, e: &'a ast::Expr) {
        self.0.uses_this |= matches!(e.kind, ast::ExprKind::This | ast::ExprKind::Super);
        self.0.awaits |= matches!(e.kind, ast::ExprKind::Await(_));
    }
}

/// The facts of a function with the source `source`, read from it.
fn read(source: FnSource) -> BodyFacts {
    let mut f = Finder(BodyFacts {
        uses_this: false,
        awaits: false,
    });
    match source {
        FnSource::Decl(decl) => walk_fn(decl, &mut f),
        FnSource::Default(_, body) => walk_block(body, &mut f),
    }
    f.0
}

/// The facts of function `f`: those its unit noted, else what its source says. `None` for one
/// without a source.
pub(crate) fn of(f: &FnInfo) -> Option<BodyFacts> {
    f.body_facts.or_else(|| f.source.get().map(read))
}

/// The unit in `cx` is finished: its functions' facts are noted, for the checks that have it without
/// their bodies.
pub(super) fn note(cx: &mut Ctx) {
    for i in 0..cx.info.len() {
        if let DefInfo::Fn(f) = &mut cx.info[i] {
            // A unit made over std's finished one has std's as they were noted: their bodies are
            // left out of it.
            f.body_facts = of(f);
        }
    }
}
