//! Prints of answers (#5249): a number that is the same in every program for the same answer, so
//! an answer kept from another build is compared without being read back.

use rustc_hash::FxHashMap;
use velt_sema::hir::{Def, DefId, TyId, TyKind};

use super::rows::{tag, Seen, Sink};
use crate::fingerprint::fingerprint;
use crate::lower::record::Said;
use crate::lower::Cx;
use crate::vir::{AggId, Ty};

/// Prints of what is said: the same in every program for the same.
#[derive(Default)]
pub(in crate::lower) struct Prints {
    seen: Seen<u64>,
    aggs: FxHashMap<AggId, u64>,
    contents: FxHashMap<(DefId, bool), Option<u64>>,
    /// Writes what is printed.
    says: Option<velt_sema::Contents>,
    asides: FxHashMap<velt_sema::Aside, Option<u64>>,
}

/// A print of `bytes`: of their words and how many they are.
fn mix_bytes(bytes: &[u8]) -> u64 {
    let (words, rest) = bytes.as_chunks::<8>();
    let mut last = [0; 8];
    last[..rest.len()].copy_from_slice(rest);
    let ends = [u64::from_le_bytes(last), bytes.len() as u64];
    mix((words.iter().map(|w| u64::from_le_bytes(*w))).chain(ends))
}

/// A print of `words`, in their order.
fn mix(words: impl IntoIterator<Item = u64>) -> u64 {
    // Both halves of a product of two 64-bit numbers, so that each bit of either counts.
    let step = |h: u64, w: u64| {
        let (a, b) = (
            h ^ w ^ 0x9e37_79b9_7f4a_7c15,
            h.rotate_left(32) ^ 0xf39c_c060_5ced_c835,
        );
        let m = u128::from(a) * u128::from(b);
        (m >> 64) as u64 ^ m as u64
    };
    let (mut h, mut n) = (0x243f_6a88_85a3_08d3, 0);
    for w in words {
        h = step(h, w);
        n += 1;
    }
    step(h, n)
}

impl Sink for Prints {
    type Word = u64;

    fn text(&mut self, t: &str) -> u64 {
        fingerprint(t) as u64
    }

    fn row(&mut self, r: Vec<u64>) -> u64 {
        mix(r)
    }

    fn seen(&mut self) -> &mut Seen<u64> {
        &mut self.seen
    }
}

impl Prints {
    /// The numbers of functions are a pass's.
    pub(super) fn new_pass(&mut self) {
        self.seen.works = None;
    }
}

impl Cx<'_> {
    /// A print of an answer; `None` for one that is the program's.
    pub(in crate::lower) fn print_said(&mut self, is: &Said) -> Option<u64> {
        let mut prints = std::mem::take(&mut self.prints);
        let print = self.print_with(is, &mut prints);
        self.prints = prints;
        print
    }

    fn print_with(&mut self, is: &Said, prints: &mut Prints) -> Option<u64> {
        match is {
            Said::Agg(a) => Some(self.print_agg(*a, prints)),
            Said::Content(d, body) => {
                if let Some(&p) = prints.contents.get(&(*d, *body)) {
                    return p;
                }
                let p = self.print_content(*d, *body, prints);
                prints.contents.insert((*d, *body), p);
                p
            }
            Said::List(l) => {
                let mut row = vec![u64::from(tag::LIST)];
                for s in l {
                    row.push(self.print_with(s, prints)?);
                }
                Some(mix(row))
            }
            s => self.write_said(s, prints),
        }
    }

    /// A print of what sema says of `d`, or of what its callers go by.
    fn print_content(&mut self, d: DefId, body: bool, prints: &mut Prints) -> Option<u64> {
        let hir = self.hir;
        let mut says = prints.says.take().unwrap_or_default();
        let (bytes, asides) = match body {
            true => says.of(hir.def(d)),
            false => says.of_signature(hir.def(d)),
        };
        let mut row = Vec::with_capacity(asides.len() + 1);
        row.push(mix_bytes(bytes));
        let known = asides.iter().all(|a| {
            let p = match prints.asides.get(a) {
                Some(&p) => p,
                None => {
                    let p = self.print_aside(*a, prints);
                    prints.asides.insert(*a, p);
                    p
                }
            };
            row.extend(p);
            p.is_some()
        });
        prints.says = Some(says);
        known.then(|| mix(row))
    }

    /// Is some part of `t` still to be worked out (`TyKind::Op`)? Yes for one nested very deep.
    fn holds_op(&self, t: TyId, depth: u32) -> bool {
        let any = |ts: &[TyId]| ts.iter().any(|t| self.holds_op(*t, depth + 1));
        depth > 32
            || match self.raw_kind(t) {
                TyKind::Op(..) => true,
                TyKind::Adt(_, args) | TyKind::Dyn(_, args) | TyKind::Tuple(args) => any(args),
                TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) | TyKind::Ptr(e) => {
                    any(&[*e])
                }
                TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => any(&[*a, *b]),
                TyKind::FnPtr {
                    params,
                    ret,
                    throws,
                    ..
                } => any(params) || any(&[*ret, *throws]),
                _ => false,
            }
    }

    /// What a number of the program's own means.
    fn print_aside(&mut self, a: velt_sema::Aside, prints: &mut Prints) -> Option<u64> {
        use velt_sema::Aside;
        let row = match a {
            Aside::Def(d) if matches!(self.hir.def(d), Def::Absent) => vec![0],
            Aside::Def(d) => vec![1, self.write_def(d, prints)?],
            Aside::Ty(t) => match self.write_ty(t, prints) {
                Some(p) => vec![2, p],
                // `TyOp`'s numbers are sema's: another alias or form has them in another program.
                None if self.holds_op(t, 0) => return None,
                None => vec![3, prints.text(&self.type_key(t))],
            },
            Aside::File(f) => {
                let path = self.locs.as_ref().and_then(|l| l.shown_path(f));
                vec![4, prints.text(path.unwrap_or_default())]
            }
            Aside::Export(i) => {
                vec![5, prints.text(&self.hir.c_export(i).name)]
            }
            // Where the module's variables are is asked by what reads them.
            Aside::Slot(i) => {
                let d = *self.hir.module_state()?.slots.get(i as usize)?;
                vec![6, u64::from(i), self.print_aside(Aside::Def(d), prints)?]
            }
            Aside::Impl(i) => {
                let i = self.hir.imp(i);
                let (iface, ty) = (i.iface, i.ty);
                let of = self.print_aside(Aside::Def(iface), prints)?;
                vec![7, of, self.print_aside(Aside::Ty(ty), prints)?]
            }
        };
        Some(mix(row))
    }

    /// A layout's size and fields.
    fn print_agg(&self, a: AggId, prints: &mut Prints) -> u64 {
        if let Some(&p) = prints.aggs.get(&a) {
            return p;
        }
        let l = &self.aggs[a.0 as usize];
        let mut row = vec![u64::from(l.size), u64::from(l.align)];
        for (t, at) in &l.fields {
            row.push(match t {
                Ty::Agg(i) => self.print_agg(*i, prints),
                t => prints.text(&format!("{t:?}")),
            });
            row.push(u64::from(*at));
        }
        let p = mix(row);
        prints.aggs.insert(a, p);
        p
    }
}
