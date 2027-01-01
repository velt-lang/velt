//! `velt dev`: who releases an argument that the function called keeps.
//!
//! An argument is passed as the same pointer whether the function borrows it or takes it over; what differs is who
//! releases it. A build decides by the body (velt_sema `ownership::infer`): the first line that keeps a param
//! (`list.push(p)`) makes the function take it. Under `velt dev` that line is an edit like any other, and a frame
//! that runs would release what the new code has released already, or neither would. So there a function of the
//! program's own never takes an argument: its caller releases it after the call, whatever the body does, and a
//! function that keeps it takes a share of its own when it is called.
//!
//! The check is the same for both, and what a build refuses `velt dev` refuses too. An argument is evaluated as one
//! that is taken, so what a caller still needs, or passes twice in one call, is shared as in a build.
//!
//! A string is taken as in a build: `s += t` grows one in place only where nobody else has a share of it. With its
//! caller's, a function that appends to what it is given and gives it back would copy the text at every call.

use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use crate::lower::operand::proj;
use crate::lower::{Cx, FnLower};
use crate::vir::{Operand, Place, Proj, Rvalue, Ty};

impl Cx<'_> {
    /// Is param `i` of `def` one that its body keeps and that is lent to it all the same (module docs)?
    pub(in crate::lower) fn lent_param(&mut self, def: DefId, i: usize) -> bool {
        let f = self.fn_def(def);
        let Some(p) = f.params.get(i).filter(|p| p.mode == PassMode::Owned) else {
            return false;
        };
        let ty = p.ty;
        // The state of an async function or a generator owns its params in any version. A closure's modes are
        // its type's, but for the functions it takes (velt_sema `ownership::kept_fns`). What the compiler writes
        // itself (`<any as () => number>`) takes what it takes in any version, and is called by code that knows it.
        let own = i < 64
            && self.is_edited(f)
            && !(f.is_async || f.is_generator || f.name.contains(['<', '{']))
            && f.captures.is_empty();
        own && !self.mentions_params(ty)
            && !matches!(self.kind(ty), TyKind::FnPtr { .. } | TyKind::Closure(_))
            && self.tracked(ty)
            && !self.may_be_string(ty)
            && self.unshareable_part(ty).is_none()
    }

    /// Is a value of type `t` a string, or may it be one (`string | null`, `string | number`)?
    fn may_be_string(&mut self, t: TyId) -> bool {
        match self.kind(t) {
            TyKind::Str => true,
            TyKind::Option(of, _) => self.may_be_string(of),
            _ if self.is_union(t) => {
                (self.part_types(t).into_iter()).any(|m| self.may_be_string(m))
            }
            _ => false,
        }
    }

    /// Is `f` in a file that is edited while the program runs (`LowerOptions::edited_files`)?
    fn is_edited(&self, f: &hir::FnDef) -> bool {
        let edited = self.locs.as_ref().map(|l| &l.edited);
        edited.is_some_and(|e| e.get(f.span.file.0 as usize) == Some(&true))
    }

    /// How `def` is given its params, captures first.
    pub(in crate::lower) fn passed_modes(&mut self, def: DefId) -> Vec<PassMode> {
        let modes: Vec<PassMode> = self.fn_def(def).params.iter().map(|p| p.mode).collect();
        let lent = |(i, m)| match m == PassMode::Owned && self.lent_param(def, i) {
            true => PassMode::Borrow,
            false => m,
        };
        modes.into_iter().enumerate().map(lent).collect()
    }

    /// Which params of `def` from `skip` on are lent ones it keeps (bit `i`: param `skip + i`).
    pub(in crate::lower) fn lent_mask(&mut self, def: DefId, skip: usize) -> u64 {
        let n = self.fn_def(def).params.len().saturating_sub(skip).min(64);
        let lent = (0..n).filter(|&i| self.lent_param(def, skip + i));
        lent.fold(0, |m, i| m | 1 << i)
    }
}

impl FnLower<'_, '_> {
    /// Gives this function, `def`, a share of its own of each param that is lent to it and that it keeps.
    pub(in crate::lower) fn share_lent_params(&mut self, def: DefId, f: &hir::FnDef) {
        let mask = self.cx.lent_mask(def, 0);
        match mask {
            0 => self.cx.lent_params.remove(&def),
            _ => self.cx.lent_params.insert(def, mask),
        };
        for (_, p) in (f.params.iter().enumerate().take(64)).filter(|(i, _)| mask >> i & 1 == 1) {
            let at = p.local.0 as usize;
            let (ty, held) = (self.info[at].ty, self.info[at].vir);
            let Some(l) = held else { continue };
            let vt = self.cx.ty(ty);
            let v = self.owned_copy(l, vt, ty);
            self.assign(Place::local(l), Rvalue::Use(v));
        }
    }

    /// The caller releases the arguments `lent` ([`lent_args`]) after the call.
    pub(in crate::lower) fn own_lent_args(&mut self, lent: Vec<(Operand, hir::TyId)>) {
        lent.into_iter()
            .for_each(|(v, ty)| self.own_lent_arg(v, ty));
    }

    fn own_lent_arg(&mut self, v: Operand, ty: hir::TyId) {
        if self.dead() || !self.tracked(ty) {
            return;
        }
        let ty = self.sub(ty);
        let vt = self.cx.ty(ty);
        let held = match vt {
            Ty::Agg(_) => {
                let p = self.copy_to_temp(v, Ty::Ptr);
                proj(&Place::local(p), Proj::Deref(vt))
            }
            _ => Place::local(self.copy_to_temp(v, vt)),
        };
        self.own_place(held, ty);
    }
}

/// Those of `args` in `mask` ([`Cx::lent_mask`]), with their types, as they are passed: each where `argv`, at its
/// place of `starts`, has it.
pub(in crate::lower) fn lent_args(
    mask: u64,
    args: &[hir::Expr],
    (argv, starts): (&[Operand], &[usize]),
) -> Vec<(Operand, hir::TyId)> {
    (args.iter().enumerate().take(64))
        .filter(|(i, _)| mask >> i & 1 == 1)
        .filter_map(|(i, a)| Some((argv.get(*starts.get(i)?)?.clone(), a.ty)))
        .collect()
}
