//! The guard of the stacks in a WebAssembly program of several threads (`Target::threads`).
//!
//! WebAssembly has no protected pages, and only the first thread's stack lies where running over
//! it traps by itself (at address 0). The other threads' lie among the heap's blocks, so every
//! function that keeps locals in memory looks at the stack pointer once it lowered it, and again
//! after each allocation of a size known only at run time:
//!
//! ```text
//! load i8, ((__stack_pointer - velt_stack_low) & 0x8000_0000)
//! ```
//!
//! `velt_stack_low` is a WebAssembly global of the thread's instance that the glue sets above the
//! bottom of each stack. While the pointer is above it this reads address 0; below it the address is
//! 2 GiB, which no such memory reaches (velt_link `wasm.rs`, `--max-memory`), and the thread traps
//! before the function wrote anything. It has no branch and no size below which a frame goes
//! unchecked: engines stop a recursion of small frames only after many times the stack's size.
//!
//! What stays below the address the glue gives is for code without the check: a function that calls
//! nothing may use 128 bytes below the pointer without lowering it, and the C library's and the
//! runtime library's objects are not made here.

/// The WebAssembly global with the lowest address of the thread's stack.
pub(crate) const LOW: &str = "velt_stack_low";

/// The linker's stack pointer, as a module that doesn't have it yet declares it.
const POINTER: &str = "@__stack_pointer = external addrspace(1) global i32";

/// `ir`, a module of LLVM text, with the check in every function that has a frame.
pub(super) fn guarded(ir: &str) -> String {
    let mut out = String::with_capacity(ir.len() + ir.len() / 16);
    let mut lines = ir.lines();
    while let Some(line) = lines.next() {
        out.push_str(line);
        out.push('\n');
        if line.starts_with("define ") {
            let body: Vec<&str> = lines.by_ref().take_while(|l| *l != "}").collect();
            function(&body, &mut out);
            out.push_str("}\n");
        }
    }
    // Last: a module's target comes before its globals. (A program's text may hold these letters too.)
    if !ir.lines().any(|l| l.starts_with("@__stack_pointer = ")) {
        out.push_str(POINTER);
        out.push('\n');
    }
    // A unit that doesn't define the low end declares it, and `opt` drops a declaration nothing
    // used yet.
    let low = format!("@{LOW} = ");
    if !ir.lines().any(|l| l.starts_with(&low)) {
        out.push_str(&low);
        out.push_str("external addrspace(1) global i32\n");
    }
    out
}

/// The lines of a function's body, with its checks.
fn function(body: &[&str], out: &mut String) {
    // The frame is there from the first instruction on: the allocations of a known size in the
    // first block, and what a call copies or passes in memory.
    let first = body
        .iter()
        .position(|l| is_instruction(l))
        .unwrap_or(body.len());
    let allocated = body[first..]
        .iter()
        .take_while(|l| is_instruction(l) && alloca(l) == Some(Size::Known))
        .count();
    let entry = match body.iter().any(|l| has_frame(l)) {
        true => first + allocated,
        false => usize::MAX,
    };
    let mut n = 0;
    for (i, line) in body.iter().enumerate() {
        if i == entry {
            check(&mut n, out);
        }
        out.push_str(line);
        out.push('\n');
        if alloca(line) == Some(Size::AtRunTime) {
            check(&mut n, out);
        }
    }
}

/// Does `line` give its function a frame? An allocation; and what `llc` makes one for: arguments
/// passed in memory, and 128-bit numbers, whose arithmetic calls functions that give their result
/// there.
fn has_frame(line: &str) -> bool {
    let call = line.contains("call ") || line.contains("invoke ");
    alloca(line).is_some()
        || line.contains("i128")
        || line.contains("fp128")
        || call && (line.contains(" byval(") || line.contains(", ...)"))
}

/// An instruction, not a label, a comment or an empty line.
fn is_instruction(line: &str) -> bool {
    line.starts_with([' ', '\t']) && !line.trim_start().starts_with(';')
}

#[derive(Debug, PartialEq)]
enum Size {
    Known,
    AtRunTime,
}

/// The kind of allocation `line` is, if it is one: `%a = alloca <type>[, <int> <count>], align n`.
fn alloca(line: &str) -> Option<Size> {
    let (name, rest) = line.trim_start().split_once(" = ")?;
    let rest = rest.strip_prefix("alloca ")?;
    if !name.starts_with('%') {
        return None;
    }
    let rest = rest.split(", !").next().unwrap_or(rest);
    let at_run_time = rest.split(", ").skip(1).any(|part| {
        let count = part.split_once(' ').filter(|(ty, _)| ty.starts_with('i'));
        count.is_some_and(|(_, value)| value.starts_with('%'))
    });
    Some(match at_run_time {
        true => Size::AtRunTime,
        false => Size::Known,
    })
}

fn check(n: &mut usize, out: &mut String) {
    let k = *n;
    *n += 1;
    out.push_str(&format!(
        "  %velt.sp.{k} = load volatile i32, ptr addrspace(1) @__stack_pointer
  %velt.low.{k} = load i32, ptr addrspace(1) @{LOW}
  %velt.left.{k} = sub i32 %velt.sp.{k}, %velt.low.{k}
  %velt.over.{k} = and i32 %velt.left.{k}, -2147483648
  %velt.at.{k} = inttoptr i32 %velt.over.{k} to ptr
  %velt.seen.{k} = load volatile i8, ptr %velt.at.{k}
"
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sizes_of_allocations() {
        for (line, size) in [
            ("  %a = alloca i64, align 8", Some(Size::Known)),
            (
                "  %1 = alloca [24 x i8], align 8, !dbg !4",
                Some(Size::Known),
            ),
            ("  %a = alloca i8, i32 16, align 16", Some(Size::Known)),
            ("  %a = alloca { i32, ptr }, align 8", Some(Size::Known)),
            ("  %a = alloca i8, i32 %n, align 16", Some(Size::AtRunTime)),
            ("  %a = alloca i8, i64 %3, align 16", Some(Size::AtRunTime)),
            ("  %a = load i64, ptr %b, align 8", None),
            ("alloca:", None),
        ] {
            assert_eq!(alloca(line), size, "{line}");
        }
    }

    /// The check comes once behind the frame's allocations, and behind each of a size known only at
    /// run time; a function with no frame has none.
    #[test]
    fn checks_come_behind_what_lowers_the_pointer() {
        let ir = "define void @f(i32 %n) {\nentry:\n  %a = alloca i64, align 8\n  %b = alloca i64, \
                  align 8\n  store i64 0, ptr %a\n  br label %x\nx:\n  %c = alloca i8, i32 %n, align \
                  16\n  ret void\n}\n\ndefine i32 @g(i32 %n) {\n  ret i32 %n\n}\n\ndefine void @h(ptr \
                  %p) {\n  call void @t(ptr byval([64 x i8]) align 8 %p)\n  ret void\n}\n\ndefine void @m(ptr %p) {\n  %b = load i128, ptr %p\n  \
                  ret void\n}\n";
        let out = guarded(ir);
        let kinds: Vec<&str> = out
            .lines()
            .filter_map(|l| {
                let l = l.trim_start();
                ["define", "%a", "%b", "%c", "store", "call", "%velt.seen"]
                    .into_iter()
                    .find(|k| l.starts_with(k))
            })
            .collect();
        let want =
            "define %a %b %velt.seen store %c %velt.seen define define %velt.seen call define \
                    %velt.seen %b";
        assert_eq!(kinds.join(" "), want, "{out}");
        assert_eq!(out.lines().filter(|l| *l == POINTER).count(), 1);
        assert_eq!(out.lines().filter(|l| *l == "}").count(), 4);
    }
    /// The declaration is there once, whatever the program's own text says.
    #[test]
    fn the_stack_pointer_is_declared_where_no_line_does() {
        let text = "@s = constant [20 x i8] c\"@__stack_pointer = \\00\"\n";
        let f = "define void @f() {\n  %a = alloca i64, align 8\n  ret void\n}\n";
        let declared = |ir: &str| guarded(ir).lines().filter(|l| *l == POINTER).count();
        assert_eq!(declared(&format!("{text}\n{f}")), 1);
        assert_eq!(declared(&format!("{POINTER}\n{text}\n{f}")), 1);
    }

    /// So is the stacks' low end: the unit that defines it keeps its line, and one whose
    /// declaration `opt` dropped gets it back.
    #[test]
    fn the_low_end_is_declared_where_no_line_does() {
        let f = "define void @f() {\n  %a = alloca i64, align 8\n  ret void\n}\n";
        let lines = |ir: &str| -> Vec<String> {
            let low = |l: &&str| l.starts_with("@velt_stack_low = ");
            guarded(ir).lines().filter(low).map(String::from).collect()
        };
        assert_eq!(
            lines(f),
            ["@velt_stack_low = external addrspace(1) global i32"]
        );
        let defined = "@velt_stack_low = addrspace(1) global i32 0";
        assert_eq!(lines(&format!("{defined}\n{f}")), [defined]);
    }
}
