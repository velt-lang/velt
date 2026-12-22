//! Large functions of a WebAssembly debug build (#5540). WebAssembly allows 50,000 locals in one
//! function, and `llc -O0` can give nearly every value one: where a loop has two entries, which
//! its structured control flow can't express (an `async` function that awaits in a loop jumps
//! back into it), LLVM sends the blocks through a `br_table`, the values used across them become
//! locals, and no pass merges those afterwards. `llc -O1` leaves a few, at about twice the cost.
//!
//! So a module with a function of more than [`MAX_VALUES`] values and such a loop is compiled with
//! `-O1`, every other function in it marked `optnone`, which compiles it as `-O0` does. Any other
//! module is compiled with `-O0` as it is.

use rustc_hash::FxHashMap;

/// How many values a function with a loop of two entries may have for `-O0`: such a function had
/// 1.1 to 1.3 locals for each, so this stays under WebAssembly's limit.
const MAX_VALUES: usize = 30_000;

/// The fewest bytes a value's line has (`  %0 = or `).
const SHORTEST: usize = 10;

/// `ir` for `llc -O1`, when a function in it is too large for `-O0`.
pub(super) fn with_large_functions(ir: &str) -> Option<String> {
    with_functions_over(ir, MAX_VALUES)
}

/// [`with_large_functions`], a large function having more than `most` values.
fn with_functions_over(ir: &str, most: usize) -> Option<String> {
    // A function's text ends in a line `}`. Most are far too short to hold that many values
    // (`  %a = ...`), and are passed over by their length.
    let mut large = vec![];
    let mut at = 0;
    for end in ir.match_indices('}').map(|(i, _)| i) {
        let line = end > 0 && ir.as_bytes()[end - 1] == b'\n';
        if !line || ir.as_bytes().get(end + 1).is_some_and(|c| *c != b'\n') {
            continue;
        }
        let text = &ir[at..end];
        at = end + 1;
        if text.len() / SHORTEST <= most {
            continue;
        }
        let values = text.lines().filter(|l| l.starts_with("  %")).count();
        let define = match text.starts_with("define ") {
            true => Some(0),
            false => text.find("\ndefine ").map(|i| i + 1),
        };
        if let (true, Some(d)) = (values > most, define) {
            let body: Vec<&str> = text[d..].lines().skip(1).collect();
            if enters_a_loop_twice(&body) {
                large.push(at - 1 - (text.len() - d));
            }
        }
    }
    if large.is_empty() {
        return None;
    }
    let lines: Vec<&str> = ir.lines().collect();
    // An `alwaysinline` function can't be `optnone`: those are std's small helpers.
    let inlined: Vec<&str> = (lines.iter())
        .filter(|l| l.starts_with("attributes #") && l.contains("alwaysinline"))
        .filter_map(|l| l["attributes ".len()..].split(' ').next())
        .collect();
    let mut out = String::with_capacity(ir.len() + ir.len() / 8);
    let mut start = 0;
    for &line in &lines {
        let small = line.starts_with("define ") && !large.contains(&start);
        start += line.len() + 1;
        match small.then(|| after_params(line)).flatten() {
            Some(at) if !always_inline(&line[at..], &inlined) => {
                out.push_str(&line[..at]);
                out.push_str(" optnone noinline");
                // Given twice, `noinline` is no error.
                out.push_str(&line[at..]);
            }
            _ => out.push_str(line),
        }
        out.push('\n');
    }
    Some(out)
}

/// Has the function with the lines `body` a loop that is entered at two blocks: an edge back to a
/// block that doesn't dominate where it comes from?
fn enters_a_loop_twice(body: &[&str]) -> bool {
    let (order, preds) = control_flow(body);
    // The dominator of each block nearest to it, by position in `order` (a reverse postorder);
    // the entry is its own (Cooper, Harvey, Kennedy).
    let mut idom: Vec<Option<usize>> = vec![None; order];
    if let Some(entry) = idom.first_mut() {
        *entry = Some(0);
    }
    let mut changed = true;
    while changed {
        changed = false;
        for b in 1..order {
            let mut best: Option<usize> = None;
            for &p in &preds[b] {
                if idom[p].is_some() {
                    best = Some(best.map_or(p, |q| common(&idom, p, q)));
                }
            }
            if best != idom[b] {
                idom[b] = best;
                changed = true;
            }
        }
    }
    (0..order).any(|b| {
        let mut back = preds[b].iter().filter(|&&p| p >= b);
        back.any(|&p| common(&idom, p, b) != b)
    })
}

/// The nearest block that dominates both `a` and `b`.
fn common(idom: &[Option<usize>], mut a: usize, mut b: usize) -> usize {
    while a != b {
        let far = if a > b { &mut a } else { &mut b };
        // A dominator comes earlier in the order, so this ends.
        *far = idom[*far].unwrap_or(0);
    }
    a
}

/// How many blocks of the function with the lines `body` are reached, and for each of them, by
/// its position in a reverse postorder, the positions of the blocks that go to it.
fn control_flow(body: &[&str]) -> (usize, Vec<Vec<usize>>) {
    let mut names: FxHashMap<&str, usize> = FxHashMap::default();
    let mut next: Vec<Vec<&str>> = vec![];
    for line in body {
        if !line.starts_with(' ') {
            if let Some((name, _)) = line.split_once(':') {
                names.insert(name.trim_matches('"'), next.len());
                next.push(vec![]);
            }
            continue;
        }
        if next.is_empty() {
            next.push(vec![]);
        }
        // `br`, `switch` (its cases on lines of their own) and `invoke` name blocks as labels.
        for to in line.split("label %").skip(1) {
            let end = to.find([',', ' ', ')']).unwrap_or(to.len());
            if let Some(b) = next.last_mut() {
                b.push(to[..end].trim_matches('"'));
            }
        }
    }
    let next: Vec<Vec<usize>> = (next.iter())
        .map(|to| to.iter().filter_map(|n| names.get(n).copied()).collect())
        .collect();
    // Depth first from the entry, with a stack of its own: a block and how many of its edges
    // were followed.
    let (mut seen, mut post) = (vec![false; next.len()], vec![]);
    let mut stack = vec![(0, 0)];
    if let Some(s) = seen.first_mut() {
        *s = true;
    }
    while let Some((b, at)) = stack.pop() {
        match next.get(b).and_then(|n| n.get(at)) {
            Some(&to) => {
                stack.push((b, at + 1));
                if !std::mem::replace(&mut seen[to], true) {
                    stack.push((to, 0));
                }
            }
            None => post.push(b),
        }
    }
    post.reverse();
    let mut place = vec![usize::MAX; next.len().max(1)];
    for (i, &b) in post.iter().enumerate() {
        place[b] = i;
    }
    let mut preds = vec![vec![]; post.len()];
    for (i, &b) in post.iter().enumerate() {
        for &to in next.get(b).into_iter().flatten() {
            preds[place[to]].push(i);
        }
    }
    (post.len(), preds)
}

/// Do the attributes `attrs` of a definition hold `alwaysinline`, itself or in one of the groups
/// `inlined`?
fn always_inline(attrs: &str, inlined: &[&str]) -> bool {
    attrs
        .split(' ')
        .any(|a| a == "alwaysinline" || inlined.contains(&a))
}

/// Where the function attributes start in a `define` line: after its parameter list.
fn after_params(line: &str) -> Option<usize> {
    let name = line.find('@')?;
    let (mut depth, mut quoted) = (0usize, false);
    for (i, c) in line[name..].char_indices() {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(name + i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{after_params, enters_a_loop_twice, with_functions_over, MAX_VALUES};

    const IR: &str = "\
define internal i32 @\"big(1)\"(ptr nonnull dereferenceable(80) %p0) #0 {
entry:
  %a = add i32 1, 2
  %b = add i32 %a, 2
  %c = icmp eq i32 %b, 2
  br i1 %c, label %head, label %middle
head:
  br label %middle
middle:
  br i1 %c, label %head, label %end
end:
  ret i32 %b
}
define i32 @small(ptr dereferenceable(8) %p0) #0 !dbg !3 {
  %a = add i32 1, 2
  ret i32 %a
}
define internal i32 @helper(i32 %x) #1 {
  ret i32 %x
}
define internal i32 @other(i32 %x) alwaysinline nounwind {
  ret i32 %x
}
attributes #0 = { nounwind }
attributes #1 = { alwaysinline nounwind }
";

    /// Only the large function is optimized; a module without one is left as it is.
    #[test]
    fn functions_beside_a_large_one_are_optnone() {
        let out = with_functions_over(IR, 2).expect("`big` has three values");
        let defs: Vec<&str> = out.lines().filter(|l| l.starts_with("define")).collect();
        assert_eq!(
            defs,
            [
                "define internal i32 @\"big(1)\"(ptr nonnull dereferenceable(80) %p0) #0 {",
                "define i32 @small(ptr dereferenceable(8) %p0) optnone noinline #0 !dbg !3 {",
                "define internal i32 @helper(i32 %x) #1 {",
                "define internal i32 @other(i32 %x) alwaysinline nounwind {",
            ]
        );
        assert_eq!(out.replace(" optnone noinline", ""), IR);
        assert!(with_functions_over(IR, 3).is_none());
        assert!(with_functions_over(IR, MAX_VALUES).is_none());
    }

    /// A loop entered at its head only, a nested one, and an edge to a block already left are one
    /// entry each; a jump into a loop's middle is a second one.
    #[test]
    fn a_loop_entered_in_its_middle_has_two_entries() {
        let twice = |body: &str| enters_a_loop_twice(&body.lines().collect::<Vec<_>>());
        let loops = "\
entry:
  br label %a
a:
  br i1 %c, label %b, label %end
b:
  br i1 %c, label %b, label %back
back:
  br label %a
end:
  ret void";
        assert!(!twice(loops));
        assert!(!twice("  ret void") && !twice(""));
        // The start jumps to where the function stopped, as a `$poll` function does.
        let resumed = "\
entry:
  switch i32 %state, label %a [
    i32 1, label %b
    i32 2, label %end
  ]";
        assert!(twice(&loops.replace("entry:\n  br label %a", resumed)));
        // Into a block after the loop: no second entry.
        let after = resumed.replace("label %b\n", "label %end\n");
        assert!(!twice(&loops.replace("entry:\n  br label %a", &after)));
    }

    #[test]
    fn attributes_start_after_the_parameters() {
        let line = "define void @\"f)\"(ptr align(8) %a, i32 %b) #0 {";
        assert_eq!(after_params(line).map(|i| &line[i..]), Some(" #0 {"));
        assert_eq!(after_params("define void @f"), None);
    }
}
