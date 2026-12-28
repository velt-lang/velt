//! The functions earlier debug builds compiled, in the build cache under the key of their lowered
//! code ([`super::key`]): a build that finds one runs no pass over it and compiles nothing.
//!
//! `VELT_KEPT_FUNCTIONS=off` compiles every function (what Cranelift made of the same IR before
//! still comes from its own cache).

use velt_build_cache::{Cache, Key};
use velt_codegen_cl::Refs;
use velt_vir::vir::{FuncId, Function, Program};

use super::key::{Parts, Table};
use super::Steps;

const KIND: &str = "fn";

/// The store, and what the keys of the program's functions have in common.
pub(super) struct Before {
    cache: &'static Cache,
    table: Table,
}

impl Before {
    /// `None` without a build cache, or when the build was asked to compile everything.
    pub fn wanted(program: &Program, build: &dyn Fn() -> String) -> Option<Before> {
        if std::env::var("VELT_KEPT_FUNCTIONS").is_ok_and(|v| crate::build_cache::is_off(&v)) {
            return None;
        }
        Some(Before {
            cache: crate::build_cache::cache()?,
            table: Table::new(program, &build()),
        })
    }

    pub fn key(
        &self,
        steps: &Steps,
        program: &Program,
        id: FuncId,
        func: &Function,
    ) -> (Key, Refs) {
        let (parts, refs) = Parts::of(&self.table, program, &steps.plan, id, func);
        (parts.key(), refs)
    }

    pub fn get(&self, key: &Key) -> Option<Vec<u8>> {
        self.cache.get_key(KIND, key)
    }

    pub fn put(&self, key: &Key, stored: &[u8]) {
        self.cache.put_key(KIND, key, stored);
    }
}
