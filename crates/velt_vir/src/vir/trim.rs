//! The room a function's lists have beyond what they hold.

use super::Function;

/// Gives back `list`'s room beyond what it holds. Not `shrink_to_fit`: that asks the allocator to make
/// the block smaller, and mimalloc answers with the same block while half of it or more is used, so a
/// list that grew by doubling would keep all of its room.
fn fit<T>(list: &mut Vec<T>) {
    if list.capacity() > list.len() {
        let mut new = Vec::with_capacity(list.len());
        new.append(list);
        *list = new;
    }
}

impl Function {
    /// Gives back the room its lists grew beyond what they hold. Lowering adds to them one
    /// statement at a time, and most blocks have one or two where a list starts with room for
    /// four, while a program's functions are all held until they are compiled.
    pub fn trim(&mut self) {
        fit(&mut self.locals);
        fit(&mut self.blocks);
        for b in &mut self.blocks {
            fit(&mut b.stmts);
        }
        fit(&mut self.locs);
        self.locs.iter_mut().for_each(fit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vir::{BasicBlock, Linkage, LocalDecl, Stmt, Terminator, Ty};

    #[test]
    fn a_trimmed_function_has_no_room_left_and_all_it_had() {
        let mut f = Function::new("f".into(), vec![], Ty::Unit, Linkage::Internal);
        for n in 0..5 {
            let mut stmts = Vec::with_capacity(8);
            stmts.resize(n, Stmt::Nop);
            let term = Terminator::Unreachable;
            f.blocks.push(BasicBlock { stmts, term });
            f.locs.push(vec![None; n + 1]);
            f.locals.push(LocalDecl::new(Ty::I64, None));
        }
        let whole = format!("{f:?}");
        // Another block each, not the old one: its address is what the allocator would have kept.
        let old = f.blocks[4].stmts.as_ptr();
        f.trim();
        assert_eq!(format!("{f:?}"), whole);
        assert_ne!(f.blocks[4].stmts.as_ptr(), old);
        assert_eq!((f.locals.capacity(), f.blocks.capacity()), (5, 5));
        for (n, (b, l)) in f.blocks.iter().zip(&f.locs).enumerate() {
            assert_eq!((b.stmts.capacity(), l.capacity()), (n, n + 1));
        }
    }
}
