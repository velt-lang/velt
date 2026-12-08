//! [`SyncCell`]: a `RefCell` for the checker's memos that threads may share (`crate::par`).

use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

/// A memo of the checker's context that the threads of a pass may read and fill: a `RefCell`'s
/// `borrow` and `borrow_mut` over a lock. As with a `RefCell`, a `borrow_mut` while the cell is
/// borrowed on the same thread is a bug, and stops with an internal error instead of waiting
/// for itself.
#[derive(Default)]
pub(crate) struct SyncCell<T>(RwLock<T>);

impl<T> SyncCell<T> {
    pub(crate) fn new(v: T) -> Self {
        SyncCell(RwLock::new(v))
    }

    /// The contents to read.
    pub(crate) fn borrow(&self) -> RwLockReadGuard<'_, T> {
        self.0.read().unwrap_or_else(|e| e.into_inner())
    }

    /// The contents to write: waits for other threads' borrows, but not for this thread's own.
    pub(crate) fn borrow_mut(&self) -> RwLockWriteGuard<'_, T> {
        match self.0.try_write() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                if crate::par::on_pass_thread() {
                    self.0.write().unwrap_or_else(|e| e.into_inner())
                } else {
                    panic!("ICE: a memo written while it is borrowed")
                }
            }
        }
    }
}

impl<T: Clone> Clone for SyncCell<T> {
    fn clone(&self) -> Self {
        SyncCell::new(self.borrow().clone())
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for SyncCell<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.borrow().fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::SyncCell;

    #[test]
    fn a_write_while_borrowed_on_the_same_thread_is_an_error_not_a_wait() {
        let c = SyncCell::new(vec![1]);
        c.borrow_mut().push(2);
        assert_eq!(*c.borrow(), [1, 2]);
        let held = c.borrow();
        let again = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            c.borrow_mut().push(3);
        }));
        assert!(again.is_err());
        drop(held);
        assert_eq!(c.clone().borrow().len(), 2);
    }
}
