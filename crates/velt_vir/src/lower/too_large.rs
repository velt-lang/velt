//! Types too large for a value (#5657): the fields of an object type, a tuple and a struct are
//! stored inside the value, so a type naming another twice is twice its size, and 30 such steps
//! are gigabytes. Layout sizes are 32-bit: a layout past [`MAX_VALUE_BYTES`] is an error naming
//! its type, never a wrapped size.

use velt_common::{Diagnostic, Span};
use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::Cx;
use crate::vir::AggLayout;

/// The largest layout of a value: what 32-bit sizes hold, also rounded up to the largest
/// alignment, 4096 (`@align`). Far more than a stack holds, as a program may name a type it
/// never holds a value of (`const xs: Huge[] = []`).
pub(super) const MAX_VALUE_BYTES: u64 = (u32::MAX as u64 + 1) - 4096;

/// A layout past the limit: its type where it is one of the program's (a function's state is
/// not), the layout's name, its size, and the user code whose lowering needed it.
pub(super) struct TooLarge {
    ty: Option<TyId>,
    name: String,
    size: u64,
    within: Span,
}

impl Cx<'_> {
    /// The layout `name` with `fields` at 64-bit offsets, `size` bytes in all. One past the
    /// limit is noted for [`too_large_diagnostics`](Self::too_large_diagnostics), and its
    /// placeholder, one 8-byte slot, keeps the types holding it small: only the innermost type
    /// too large is reported.
    pub(super) fn checked_layout(
        &mut self,
        name: String,
        size: u64,
        align: u32,
        fields: Vec<(crate::vir::Ty, u64)>,
    ) -> AggLayout {
        let fits = size <= MAX_VALUE_BYTES;
        if !fits {
            self.too_large.push(TooLarge {
                ty: self.lay.laying.last().copied(),
                name: name.clone(),
                size,
                within: self.too_large_site(),
            });
        }
        // Offsets of a layout that fits are below its size.
        let at = |off: u64| if fits { off as u32 } else { 0 };
        AggLayout {
            name,
            size: if fits { size as u32 } else { align.max(8) },
            align,
            fields: fields.into_iter().map(|(t, off)| (t, at(off))).collect(),
        }
    }

    /// The user code being lowered, or the function being built or the program's entry where a
    /// layout is needed before its first expression.
    fn too_large_site(&self) -> Span {
        let of = |d: Option<DefId>| match d.map(|d| self.hir.def(d)) {
            Some(hir::Def::Fn(f)) => f.span,
            _ => Span::DUMMY,
        };
        let is_user =
            |s: &Span| *s != Span::DUMMY && !self.locs.as_ref().is_some_and(|m| m.is_std(*s));
        [self.user_site, of(self.cur_def), of(self.hir.entry())]
            .into_iter()
            .find(is_user)
            .unwrap_or(Span::DUMMY)
    }

    /// Errors for the types too large for a value, one per type.
    pub(super) fn too_large_diagnostics(&self) -> Vec<Diagnostic> {
        let mut seen = rustc_hash::FxHashSet::default();
        let mut out = vec![];
        for l in &self.too_large {
            let (what, declared) = self.too_large_name(l.ty, &l.name);
            if !seen.insert(what.clone()) {
                continue;
            }
            let span = declared.unwrap_or(l.within);
            let (size, most) = (l.size, MAX_VALUE_BYTES);
            out.push(
                Diagnostic::error(
                    format!("{what} is too large: its value takes {size} bytes, and the most is {most}"),
                    span,
                )
                .with_note("the fields of an object type, a struct and a tuple are stored inside the value, so a type that names another twice is twice its size: hold the large parts in arrays or in class instances"),
            );
        }
        out
    }

    /// What a layout `name` of type `ty` is called in its error, and where the type is written.
    fn too_large_name(&self, ty: Option<TyId>, name: &str) -> (String, Option<Span>) {
        let Some(t) = ty else {
            return (format!("`{name}`"), None);
        };
        match self.kind(t) {
            TyKind::Adt(d, _) => match self.hir.def(d) {
                hir::Def::Adt(a) => {
                    let written = (a.span != Span::DUMMY).then_some(a.span);
                    (format!("the type `{}`", a.name), written)
                }
                hir::Def::Enum(e) => (format!("the type `{}`", e.name), Some(e.span)),
                _ => (format!("the type `{name}`"), None),
            },
            TyKind::Tuple(ts) => (format!("a tuple of {} elements", ts.len()), None),
            TyKind::Option(e, _) => {
                let (what, declared) = self.too_large_name(Some(e), name);
                (format!("{what} with `null` or `undefined`"), declared)
            }
            _ => (format!("`{name}`"), None),
        }
    }
}
