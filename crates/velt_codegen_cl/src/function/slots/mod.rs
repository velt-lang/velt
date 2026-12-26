//! Stack slots for memory locals, shared by locals that are never live at the same time.
//!
//! VIR names every temporary, and every aggregate local (a string, a union, an optional, a
//! struct) lives in memory, so a long function has thousands of them: a slot of its own for
//! each made frames of 100–400 KB (a server renderer's generator, #2048), and a recursion a few
//! dozen levels deep overflowed the stack in a debug build. LLVM splits most of them into
//! registers (SROA); Cranelift keeps every slot. So locals share slots here, the way a register
//! allocator shares registers:
//!
//! 1. **Live range.** The hull of the points where the local is live or accessed
//!    (`velt_vir::memory_lives`, which follows pointers to it as well): its value matters from a
//!    write to a later read. A local whose address leaves the function's registers (stored to
//!    memory, returned) is *escaped*: it keeps a slot of its own.
//! 2. **Assignment.** Locals are assigned in order of range start to the best-fitting slot whose
//!    locals' ranges have all ended (linear scan); a slot grows to its largest local.
//!
//! Locals that debug info describes keep a keyed slot of their own (debug_info finds them by
//! key), as do parameters; escaped locals keep a slot of their own without a key.

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};

use velt_vir::memory_lives::Lives;
use velt_vir::vir::{self, Ty};

use crate::abi::size_align;
use crate::CodegenResult;

/// Where each memory local goes: `local_slot[i]` indexes `slots` for a memory local `i`.
pub(super) struct SlotPlan {
    pub(super) local_slot: Vec<Option<u32>>,
    pub(super) slots: Vec<PlannedSlot>,
}

/// One stack slot: its size, alignment, and the local it is keyed by (debug info), if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PlannedSlot {
    pub(super) size: u32,
    pub(super) align: u32,
    pub(super) key: Option<u32>,
}

/// Plan the slots of `function`'s memory locals; `keyed(i)` says whether local `i` needs a
/// keyed slot of its own.
pub(super) fn plan(
    program: &vir::Program,
    function: &vir::Function,
    in_memory: &[bool],
    keyed: &dyn Fn(usize) -> bool,
) -> CodegenResult<SlotPlan> {
    plan_counted(program, function, in_memory, keyed).map(|(plan, _)| plan)
}

/// [`plan`], and the number of block visits its liveness walks made (for tests of its cost).
pub(super) fn plan_counted(
    program: &vir::Program,
    function: &vir::Function,
    in_memory: &[bool],
    keyed: &dyn Fn(usize) -> bool,
) -> CodegenResult<(SlotPlan, u64)> {
    let size_align = |ty| size_align(program, ty);
    let n = function.locals.len();
    let mut local_slot = vec![None; n];
    let mut slots = Vec::new();
    // Candidates for sharing, by local.
    let mut shared = vec![false; n];
    for (i, local) in function.locals.iter().enumerate() {
        if !in_memory[i] || local.ty == Ty::Unit {
            continue;
        }
        let (size, align) = size_align(local.ty)?;
        if keyed(i) || i < function.params.len() {
            local_slot[i] = Some(slots.len() as u32);
            slots.push(PlannedSlot {
                size: size.max(1),
                align,
                key: Some(i as u32),
            });
        } else {
            shared[i] = true;
        }
    }
    if !shared.contains(&true) {
        return Ok((SlotPlan { local_slot, slots }, 0));
    }
    let scan = Lives::new(program, function, in_memory, &shared);
    let (ranges, visits) = scan.ranges();

    // Escaped and unaccessed locals first: each escaped one alone, the unaccessed ones
    // (never named by the code) in one slot.
    let mut intervals = Vec::new();
    let mut unused = Vec::new();
    for i in 0..n {
        if !shared[i] {
            continue;
        }
        let (size, align) = size_align(function.locals[i].ty)?;
        let size = size.max(1);
        if scan.escaped(i) {
            local_slot[i] = Some(slots.len() as u32);
            slots.push(PlannedSlot {
                size,
                align,
                key: None,
            });
        } else {
            match ranges[i] {
                Some((start, end)) => intervals.push((start, end, i, size, align)),
                None => unused.push((i, size, align)),
            }
        }
    }
    intervals.sort_unstable_by_key(|&(start, _, i, _, _)| (start, i));
    // Linear scan: `active` holds (end, slot) of the slots in use; `free` the others by size.
    let mut active: BinaryHeap<Reverse<(u32, u32)>> = BinaryHeap::new();
    let mut free: BTreeSet<(u32, u32)> = BTreeSet::new();
    for (start, end, i, size, align) in intervals {
        while let Some(&Reverse((e, s))) = active.peek() {
            if e >= start {
                break;
            }
            active.pop();
            free.insert((slots[s as usize].size, s));
        }
        // The smallest free slot that fits, else the largest one (grown), else a new one.
        let pick = free
            .range((size, 0)..)
            .next()
            .or_else(|| free.iter().next_back())
            .copied();
        let s = match pick {
            Some(key) => {
                free.remove(&key);
                let slot = &mut slots[key.1 as usize];
                slot.size = slot.size.max(size);
                slot.align = slot.align.max(align);
                key.1
            }
            None => {
                slots.push(PlannedSlot {
                    size,
                    align,
                    key: None,
                });
                slots.len() as u32 - 1
            }
        };
        local_slot[i] = Some(s);
        active.push(Reverse((end, s)));
    }
    if !unused.is_empty() {
        let size = unused.iter().map(|u| u.1).max().unwrap_or(1);
        let align = unused.iter().map(|u| u.2).max().unwrap_or(1);
        let s = slots.len() as u32;
        slots.push(PlannedSlot {
            size,
            align,
            key: None,
        });
        for (i, _, _) in unused {
            local_slot[i] = Some(s);
        }
    }
    Ok((SlotPlan { local_slot, slots }, visits))
}
