//! Which bytes of a function's locals are ever used: a lane nobody reads is not worth a vector
//! (#4213).
//!
//! A copied struct of which the function then reads one field (`ch.tryReceive()?.l`) has one
//! lane in use. As vector copies, LLVM's scalar replacement splits its local into vector pieces
//! instead of fields: where the paths that write it meet there is a vector phi, and a lane
//! extract per read. Lane by lane, the unused ones are deleted. A struct that is copied whole
//! into memory, or whose fields are all read, has every lane in use.
//!
//! Flow-insensitive: a byte of a local is in use when some statement reads it other than to
//! copy it into bytes of a local that are not in use.

use velt_vir::vir::{
    AggLayout, Callee, Function, Local, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

use super::places::{local_bytes, pointer_reads};

/// Locals larger than this count as in use as a whole.
const MAX_BYTES: u64 = 1024;

/// Per local, per byte: whether it is in use. An empty list: the whole local is.
pub(super) struct Live(Vec<Vec<bool>>);

/// `size` bytes of `dest` from `from` are those of `src`.
struct Copied {
    dest: (Local, u64),
    src: (Local, u64),
    size: u64,
}

struct Reads<'a> {
    aggs: &'a [AggLayout],
    func: &'a Function,
    live: Live,
    copies: Vec<Copied>,
}

impl Live {
    /// The bytes of `func`'s locals in use; `taken` are the locals whose address is taken.
    pub(super) fn of(aggs: &[AggLayout], func: &Function, taken: &[bool]) -> Live {
        let bytes = (func.locals.iter().enumerate())
            .map(|(l, decl)| {
                let size = match decl.ty {
                    Ty::Agg(id) => aggs.get(id.0 as usize).map_or(0, |a| u64::from(a.size)),
                    t => u64::from(t.scalar_size().unwrap_or(0)),
                };
                let tracked = taken.get(l) == Some(&false) && size <= MAX_BYTES;
                vec![false; if tracked { size as usize } else { 0 }]
            })
            .collect();
        let mut r = Reads {
            aggs,
            func,
            live: Live(bytes),
            copies: Vec::new(),
        };
        for block in &func.blocks {
            for s in &block.stmts {
                r.stmt(s);
            }
            r.terminator(&block.term);
        }
        r.spread();
        r.live
    }

    /// Whether a byte of the `size` bytes from `at` of `local` is in use.
    fn any(&self, (local, at): (Local, u64), size: u64) -> bool {
        match self.0.get(local.0 as usize) {
            Some(bytes) if !bytes.is_empty() => {
                let range = at as usize..(at + size) as usize;
                bytes.get(range).is_none_or(|b| b.contains(&true))
            }
            _ => true,
        }
    }

    /// Whether place `p` may be read: not a local's bytes, or bytes in use.
    pub(super) fn used(&self, aggs: &[AggLayout], func: &Function, p: &Place) -> bool {
        local_bytes(aggs, func, p).is_none_or(|(l, at, size)| self.any((l, at), size))
    }

    /// Marks the bytes as in use; whether any was not.
    fn mark(&mut self, (local, at): (Local, u64), size: u64) -> bool {
        let Some(bytes) = self.0.get_mut(local.0 as usize) else {
            return false;
        };
        let to = at.saturating_add(size).min(bytes.len() as u64);
        let (from, to) = (at as usize, to as usize);
        let mut new = false;
        for b in bytes.get_mut(from..to).unwrap_or_default() {
            new |= !*b;
            *b = true;
        }
        new
    }
}

impl Reads<'_> {
    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Assign(d, rv) => {
                self.pointers(d);
                match rv {
                    Rvalue::Use(o) => self.copy(local_bytes(self.aggs, self.func, d), o),
                    Rvalue::Aggregate(id, ops) => {
                        let dest = local_bytes(self.aggs, self.func, d);
                        for (k, o) in ops.iter().enumerate() {
                            let field = self.aggs.get(id.0 as usize);
                            let off = field.and_then(|a| a.fields.get(k)).map(|f| u64::from(f.1));
                            self.copy(dest.zip(off).map(|((l, at, n), o)| (l, at + o, n)), o);
                        }
                    }
                    Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => self.read(a),
                    Rvalue::Binary(_, a, b) => {
                        self.read(a);
                        self.read(b);
                    }
                    Rvalue::Intrinsic(_, ops) => ops.iter().for_each(|o| self.read(o)),
                    Rvalue::AddrOf(p) => self.pointers(p),
                }
            }
            Stmt::MemCopy { dst, src, .. } => {
                self.read(dst);
                self.read(src);
            }
            Stmt::MemCopyDyn { dst, src, len, .. } => {
                self.read(dst);
                self.read(src);
                self.read(len);
            }
            Stmt::MemSet { dst, byte, len } => {
                self.read(dst);
                self.read(byte);
                self.read(len);
            }
            Stmt::Nop => {}
        }
    }

    fn terminator(&mut self, t: &Terminator) {
        match t {
            Terminator::Branch { cond: o, .. }
            | Terminator::Switch { value: o, .. }
            | Terminator::Return(o) => self.read(o),
            Terminator::Call {
                callee, args, dest, ..
            } => {
                if let Callee::Ptr(through) = callee {
                    self.read(&through.target);
                }
                args.iter().for_each(|o| self.read(o));
                if let Some(d) = dest {
                    self.pointers(d);
                }
            }
            Terminator::Goto(_) | Terminator::Unreachable => {}
        }
    }

    /// The pointers on the way to `p` are read.
    fn pointers(&mut self, p: &Place) {
        for at in pointer_reads(p) {
            self.read(&Operand::Copy(at));
        }
    }

    fn read(&mut self, o: &Operand) {
        let Operand::Copy(p) = o else { return };
        self.pointers(p);
        if p.proj.iter().any(|proj| matches!(proj, Proj::Deref(_))) {
            return;
        }
        // A place whose bytes are not known: all of its local.
        let (l, at, size) =
            (local_bytes(self.aggs, self.func, p)).unwrap_or((p.local, 0, u64::MAX));
        self.live.mark((l, at), size);
    }

    /// `o` copied into the bytes of a local from `dest`, or into other memory (`None`).
    fn copy(&mut self, dest: Option<(Local, u64, u64)>, o: &Operand) {
        let Operand::Copy(p) = o else { return };
        let src = local_bytes(self.aggs, self.func, p);
        match (dest, src) {
            (Some((l, at, _)), Some((m, from, size))) if self.tracked(l) => {
                self.copies.push(Copied {
                    dest: (l, at),
                    src: (m, from),
                    size,
                });
            }
            _ => self.read(o),
        }
    }

    fn tracked(&self, l: Local) -> bool {
        !self.live.0[l.0 as usize].is_empty()
    }

    /// Use of the bytes a copy writes is use of the bytes it reads, back through every copy.
    fn spread(&mut self) {
        let mut into: Vec<Vec<usize>> = vec![Vec::new(); self.func.locals.len()];
        for (c, copy) in self.copies.iter().enumerate() {
            into[copy.dest.0 .0 as usize].push(c);
        }
        let mut todo: Vec<usize> = (0..into.len()).filter(|&l| !into[l].is_empty()).collect();
        while let Some(l) = todo.pop() {
            for &c in &into[l] {
                let Copied { dest, src, size } = &self.copies[c];
                let mut new = false;
                for i in 0..*size {
                    if self.live.any((dest.0, dest.1 + i), 1) {
                        new |= self.live.mark((src.0, src.1 + i), 1);
                    }
                }
                if new {
                    todo.push(src.0 .0 as usize);
                }
            }
        }
    }
}
