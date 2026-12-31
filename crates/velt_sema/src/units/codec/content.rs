//! What a definition says, as bytes that are the same in every program that has it (#5249): its
//! encoding with the program's own numbers put aside in the order they come ([`Aside`]). Two
//! definitions say the same when the bytes are the same and each number put aside means the same
//! in its program, which the reader decides (a definition by its name, a type by its structure).
//!
//! What the reader has to see to:
//! - A type's structure can hold numbers of the program: those of `TyKind::Op` (`TyOp::Alias`,
//!   `Convert`, `Inline`, `ErrSite`) are sema's, and one number can be another alias or form in
//!   another program. Such types are not the same for having the same numbers.
//! - The slots of method calls (`Callee::Virtual`, `Dyn`, `ParamMethod`) and the indices of
//!   fields and variants stay in the bytes. They count in a definition that is put aside, or is
//!   behind a type that is: the same slot is another method where that definition says something
//!   else.
//!
//! Nothing here is saved. A definition (`hir::Def`) holds no hash map, whose order would follow
//! the numbers, and no AST.

use velt_common::{FileId, Span};

use super::{Codec, Reader, Writer};
use crate::hir::{
    Body, Callee, Capture, Def, DefId, Expr, ExprKind, FnDef, Intrinsic, Lit, Param, TyId,
};

/// A number that is the program's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Aside {
    Def(DefId),
    Ty(TyId),
    File(FileId),
    /// An interface's implementation (`hir::Program::impls`).
    Impl(u32),
    /// A C export (`hir::Program::c_exports`).
    Export(u32),
    /// A slot of the module state (`hir::ModuleState::slots`): what evaluates the initializer of
    /// the slot's global.
    Slot(u32),
    /// A place in another file than the definition's ([`Contents::of_moved`]).
    At(Span),
}

/// What a writer keeps out of its bytes.
#[derive(Default)]
pub(super) struct Asides {
    all: Vec<Aside>,
    /// Where the places written are counted from, when they are.
    near: Option<Near>,
}

/// The part of a file a definition's places lie in ([`Contents::of_moved`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Near {
    /// Where the definition starts: its places are counted from here.
    pub start: Span,
    /// The first and the last offset of a place; one can be before the definition (a field of its
    /// base class).
    pub first: u32,
    pub last: u32,
}

impl Near {
    /// Has the definition a place besides its own?
    pub fn has_parts(&self) -> bool {
        (self.first, self.last) != (self.start.lo, self.start.hi)
    }
}

impl Writer {
    /// Whether `a` is kept out of the bytes; it is put aside then.
    #[inline]
    pub(super) fn puts_aside(&mut self, a: Aside) -> bool {
        match &mut self.aside {
            Some(aside) => {
                aside.all.push(a);
                true
            }
            None => false,
        }
    }

    /// Whether `at` is written by how far it is from where the definition starts
    /// ([`Contents::of_moved`]); one in another file is put aside then.
    #[inline]
    pub(super) fn places_near(&mut self, at: Span) -> bool {
        let Some(near) = self.aside.as_mut().and_then(|a| a.near.as_mut()) else {
            return false;
        };
        if at.file != near.start.file {
            self.puts_aside(Aside::At(at));
            self.byte(2);
            return true;
        }
        near.first = near.first.min(at.lo);
        near.last = near.last.max(at.hi);
        let from = i64::from(at.lo) - i64::from(near.start.lo);
        self.byte(3);
        // The sign in the last bit.
        self.uint((from << 1 ^ from >> 63) as u64);
        self.uint(u64::from(at.hi.wrapping_sub(at.lo)));
        true
    }
}

/// Before what stands for an expression with a plain number of the program: no tag of `ExprKind`.
const NUMBERED: u8 = u8::MAX;

/// Writes `kind` when it names something of the program by a plain number, which is put aside;
/// `false`, and nothing written, for any other.
fn numbered(kind: &ExprKind, w: &mut Writer) -> bool {
    match kind {
        ExprKind::ToDyn { expr, impl_index } => {
            w.puts_aside(Aside::Impl(*impl_index));
            w.byte(NUMBERED);
            w.byte(0);
            expr.enc(w);
        }
        ExprKind::Call {
            callee: Callee::Intrinsic(Intrinsic::InitSlots(from, to)),
            args,
        } => {
            for slot in *from..*to {
                w.puts_aside(Aside::Slot(slot));
            }
            w.byte(NUMBERED);
            w.byte(1);
            to.saturating_sub(*from).enc(w);
            args.enc(w);
        }
        ExprKind::Call {
            callee: Callee::Intrinsic(Intrinsic::ExportedAddress),
            args,
        } => {
            let [Expr {
                kind: ExprKind::Lit(Lit::Int(n)),
                ty,
                span,
            }] = args.as_slice()
            else {
                return false;
            };
            let Ok(n) = u32::try_from(n.get()) else {
                return false;
            };
            w.puts_aside(Aside::Export(n));
            w.byte(NUMBERED);
            w.byte(2);
            ty.enc(w);
            span.enc(w);
        }
        _ => return false,
    }
    true
}

impl Codec for Expr {
    fn enc(&self, w: &mut Writer) {
        let Expr { kind, ty, span } = self;
        if w.aside.is_none() || !numbered(kind, w) {
            kind.enc(w);
        }
        ty.enc(w);
        span.enc(w);
    }

    fn dec(r: &mut Reader) -> Self {
        // Struct expression fields are evaluated in the order written.
        Expr {
            kind: Codec::dec(r),
            ty: Codec::dec(r),
            span: Codec::dec(r),
        }
    }
}

fn signature(f: &FnDef, w: &mut Writer) {
    // Each field by name: a new one is decided on here.
    let FnDef {
        name: _,
        generics,
        params,
        ret,
        is_async,
        is_generator,
        self_ty,
        captures,
        shares_captures,
        let_go: _, // Of the body.
        body: Body { locals, block: _ },
        throws,
        span: _,
    } = f;
    (*generics, *is_async, *is_generator).enc(w);
    shares_captures.enc(w);
    params.len().enc(w);
    for Param { local, ty, mode } in params {
        (*local).enc(w);
        ty.enc(w);
        mode.enc(w);
        // What the body does to it: changes it, or keeps it in a cell.
        let local = locals.get(local.0 as usize);
        local.map(|l| (l.mutable, l.boxed, l.weak)).enc(w);
    }
    ret.enc(w);
    throws.enc(w);
    self_ty.enc(w);
    let captures: &Vec<Capture> = captures;
    captures.enc(w);
}

/// Does `x` name a type numbered `from` or later?
pub(crate) fn names_types_from<T: Codec>(x: &T, from: usize) -> bool {
    let mut w = Writer::new();
    w.aside = Some(Asides::default());
    x.enc(&mut w);
    let named = w.aside.map(|a| a.all).unwrap_or_default();
    (named.iter()).any(|a| matches!(a, Aside::Ty(t) if t.0 as usize >= from))
}

/// Writes what definitions say, one after the other, into the same room.
pub struct Contents(Writer);

impl Default for Contents {
    fn default() -> Self {
        let mut w = Writer::new();
        w.aside = Some(Asides::default());
        Contents(w)
    }
}

impl Contents {
    /// What `def` says: its bytes, and the numbers put aside.
    pub fn of(&mut self, def: &Def) -> (&[u8], &[Aside]) {
        self.write(None, |w| def.enc(w))
    }

    /// [`Self::of`], with the places counted from where the definition starts, so that one moved
    /// within its file, or to another, says the same. The lines and columns of its places are
    /// decided by where it starts and where the lines of the part of the file start that is
    /// returned (`None`: `def` has no place of its own, and its places are written as they are).
    pub fn of_moved(&mut self, def: &Def) -> (&[u8], &[Aside], Option<Near>) {
        let start = match def {
            Def::Fn(f) => f.span,
            Def::Adt(a) => a.span,
            Def::ExternFn(f) => f.span,
            Def::Enum(e) => e.span,
            Def::Global(g) => g.span,
            Def::Interface(i) => i.span,
            Def::Absent => Span::DUMMY,
        };
        let near = (start != Span::DUMMY).then_some(Near {
            start,
            first: start.lo,
            last: start.hi,
        });
        self.write(near, |w| def.enc(w));
        let w = &self.0;
        let near = w.aside.as_ref().and_then(|a| a.near);
        (&w.out, w.aside.as_ref().map_or(&[], |a| &a.all), near)
    }

    /// [`Self::of`] what other code goes by: a function without its name, place and statements,
    /// but with what its body does to the parameters; anything else whole.
    ///
    /// What the program's tables say of a function (`Program::changes_held`, `runs_code`,
    /// `fresh_closures`, `fn_wrappers`, `lock_free_callbacks`, `viewless_callbacks`, `cpu_targets`, `fn_shapes`) is not
    /// in its definition: a reader that goes by them compares them too, as
    /// `interface::hashing::Hashing::function` does.
    pub fn of_signature(&mut self, def: &Def) -> (&[u8], &[Aside]) {
        self.write(None, |w| match def {
            Def::Fn(f) => signature(f, w),
            d => d.enc(w),
        })
    }

    /// What an expression says wherever it stands: without its places.
    pub(crate) fn of_expr_anywhere(&mut self, e: &Expr) -> (&[u8], &[Aside]) {
        self.0.placeless = true;
        self.write(None, |w| {
            e.enc(w);
            w.placeless = false;
        })
    }

    fn write(&mut self, near: Option<Near>, f: impl FnOnce(&mut Writer)) -> (&[u8], &[Aside]) {
        let w = &mut self.0;
        w.out.clear();
        let aside = w.aside.get_or_insert_default();
        aside.all.clear();
        aside.near = near;
        f(w);
        // Without this a number put aside could be of an AST node, which is written once.
        debug_assert!(w.frags.is_empty(), "a definition holds AST");
        (&w.out, w.aside.as_ref().map_or(&[], |a| &a.all))
    }
}

#[cfg(test)]
#[path = "content_tests.rs"]
mod tests;
