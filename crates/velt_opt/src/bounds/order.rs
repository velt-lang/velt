//! The order `bounds` visits blocks in: a reverse postorder that puts each loop's body before
//! the blocks after the loop. Pending blocks are visited earliest first, so a loop settles before
//! what follows it starts from its exit's state: the state on the exit edge of an unsettled loop
//! (a push loop's first trip, before the facts that relate its counter and its lengths are
//! found) would reach the next loop's head first, and a join keeps only what all its arrivals
//! know.

use velt_vir::vir::Function;

use crate::visit::successors;

/// Per block, its position in the order (unreachable blocks `usize::MAX`), and whether it is a
/// loop's head: the target of an edge that does not go forward in `rank` (a reverse postorder).
/// Every cycle has such an edge, so widening at the heads alone ends the analysis; a join inside
/// a loop's body (an append's grow path rejoining) is not widened, which would push a counter's
/// interval to its type's limit before the latch adds to it.
pub(super) fn visit_order(func: &Function, rank: &[usize]) -> (Vec<usize>, Vec<bool>) {
    let n = func.blocks.len();
    let mut heads = vec![false; n];
    let mut preds: Vec<Vec<usize>> = vec![vec![]; n];
    let mut latches: Vec<(usize, usize)> = vec![];
    for (b, block) in func.blocks.iter().enumerate() {
        if rank[b] == usize::MAX {
            continue;
        }
        for s in successors(&block.term) {
            let s = s.0 as usize;
            if s >= n {
                continue;
            }
            preds[s].push(b);
            if rank[s] <= rank[b] {
                heads[s] = true;
                latches.push((b, s));
            }
        }
    }
    if latches.is_empty() {
        return (rank.to_vec(), heads);
    }
    // Per edge back to a head, the blocks of its loop: those that reach the edge's latch without
    // passing through the head. One loop per edge, not per head: a `while` nested at the top of
    // another shares its head, and its exit is in the outer loop but not in it.
    let mut loops: Vec<(usize, Vec<bool>)> = vec![];
    for &(latch, head) in &latches {
        let mut body = vec![false; n];
        body[head] = true;
        let mut stack = vec![latch];
        while let Some(b) = stack.pop() {
            if body[b] {
                continue;
            }
            body[b] = true;
            stack.extend(preds[b].iter().copied().filter(|p| rank[*p] != usize::MAX));
        }
        loops.push((head, body));
    }
    let sizes: Vec<usize> = (loops.iter())
        .map(|(_, body)| body.iter().filter(|x| **x).count())
        .collect();
    // The size of the smallest loop `b` and its successor `s` are both in (`usize::MAX` when
    // none): the smaller, the deeper `s` stays. A `while` at the top of another shares its head,
    // and neither loop's body has the other's exit, so a count of loops left does not tell them
    // apart; the inner loop is the smaller.
    let leaves = |b: usize, s: usize| {
        (loops.iter().zip(&sizes))
            .filter(|((_, body), _)| body[b] && body[s])
            .map(|(_, size)| *size)
            .min()
            .unwrap_or(usize::MAX)
    };
    // A DFS that goes first to the successors in the largest common loop (out of all loops
    // first): the first visited finish first, so they come last in the reverse postorder.
    let mut post = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    let ordered = |b: usize| {
        let mut succ: Vec<usize> = (successors(&func.blocks[b].term).into_iter())
            .map(|s| s.0 as usize)
            .filter(|s| *s < n)
            .collect();
        succ.sort_by_key(|s| std::cmp::Reverse(leaves(b, *s)));
        succ
    };
    let mut stack: Vec<(usize, Vec<usize>, usize)> = vec![(0, ordered(0), 0)];
    seen[0] = true;
    while let Some((b, succ, i)) = stack.last_mut() {
        let next = succ.get(*i).copied();
        *i += 1;
        match next {
            Some(s) if !seen[s] => {
                seen[s] = true;
                stack.push((s, ordered(s), 0));
            }
            Some(_) => {}
            None => {
                post.push(*b);
                stack.pop();
            }
        }
    }
    let mut order = vec![usize::MAX; n];
    for (r, b) in post.iter().rev().enumerate() {
        order[*b] = r;
    }
    (order, heads)
}
