//! The locals of a WebAssembly debug build's functions (#5540). WebAssembly allows 50,000 in one
//! function, and `llc -O0` can give one to nearly every value and constant: where a loop has two
//! entries, which its structured control flow can't express (an `async` function that awaits in a
//! loop jumps back into it), LLVM sends the blocks through a `br_table`, the values used across
//! them become locals, and no pass merges those afterwards.
//!
//! So the object `-O0` gives is asked how many each function has ([`too_many`]). One with a
//! function past the limit is no program an engine starts, and its IR is compiled again with
//! `-O1`, whose passes merge locals, every function marked `optnone` ([`all_optnone`]): the others
//! then leave it as `-O0` does.

/// How many locals a function may have, with room for its parameters, which engines count too.
const MAX_LOCALS: u64 = 49_000;

/// Has a function of the WebAssembly object `obj` more locals than an engine takes? False for
/// bytes that are no such object: the linker reports those.
pub(super) fn too_many(obj: &[u8]) -> bool {
    most_locals(obj).is_some_and(|n| n > MAX_LOCALS)
}

/// The most locals one function in the code section of `obj` declares; `None` without one.
fn most_locals(obj: &[u8]) -> Option<u64> {
    const CODE: u8 = 10;
    let mut at = Reader(obj.strip_prefix(b"\0asm\x01\0\0\0")?);
    loop {
        let (id, size) = (at.byte()?, at.uint()?);
        let section = at.take(size)?;
        if id != CODE {
            continue;
        }
        let mut code = Reader(section);
        let mut most = 0;
        for _ in 0..code.uint()? {
            let size = code.uint()?;
            let mut body = Reader(code.take(size)?);
            // Runs of locals of one type: how many, and the type.
            let mut locals = 0u64;
            for _ in 0..body.uint()? {
                locals = locals.saturating_add(body.uint()?);
                body.byte()?;
            }
            most = most.max(locals);
        }
        return Some(most);
    }
}

/// What is left to read of an object.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(b)
    }

    /// An unsigned LEB128 number.
    fn uint(&mut self) -> Option<u64> {
        let mut n = 0;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            n |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(n);
            }
        }
        None
    }

    fn take(&mut self, n: u64) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(usize::try_from(n).ok()?)?;
        self.0 = rest;
        Some(taken)
    }
}

/// `ir` with every function `optnone`, but for `alwaysinline` ones (std's small helpers), which
/// can't be.
pub(super) fn all_optnone(ir: &str) -> String {
    let inlined: Vec<&str> = (ir.lines())
        .filter(|l| l.starts_with("attributes #") && l.contains("alwaysinline"))
        .filter_map(|l| l["attributes ".len()..].split(' ').next())
        .collect();
    let mut out = String::with_capacity(ir.len() + ir.len() / 8);
    for line in ir.lines() {
        let define = line.starts_with("define ");
        match define.then(|| after_params(line)).flatten() {
            Some(at) if !always_inline(&line[at..], &inlined) => {
                out.push_str(&line[..at]);
                // Given twice, `noinline` is no error.
                out.push_str(" optnone noinline");
                out.push_str(&line[at..]);
            }
            _ => out.push_str(line),
        }
        out.push('\n');
    }
    out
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
    use super::{after_params, all_optnone, most_locals, too_many};

    /// An object with a type section and functions declaring `runs` of `i32` locals each.
    fn object(functions: &[&[u32]]) -> Vec<u8> {
        fn uint(mut n: u32, out: &mut Vec<u8>) {
            while n >= 0x80 {
                out.push(n as u8 | 0x80);
                n >>= 7;
            }
            out.push(n as u8);
        }
        let mut code = vec![];
        uint(functions.len() as u32, &mut code);
        for runs in functions {
            let mut body = vec![];
            uint(runs.len() as u32, &mut body);
            for &n in *runs {
                uint(n, &mut body);
                body.push(0x7f);
            }
            body.push(0x0b);
            uint(body.len() as u32, &mut code);
            code.extend(body);
        }
        let mut obj = b"\0asm\x01\0\0\0\x01\x01\0\x0a".to_vec();
        uint(code.len() as u32, &mut obj);
        obj.extend(code);
        obj
    }

    #[test]
    fn the_locals_of_a_function_are_all_its_runs() {
        assert_eq!(most_locals(&object(&[&[], &[3, 300], &[7]])), Some(303));
        assert!(!too_many(&object(&[&[40_000], &[40_000]])));
        assert!(too_many(&object(&[&[1], &[30_000, 20_001]])));
    }

    /// Damaged objects and other files have none.
    #[test]
    fn bytes_that_are_no_object_have_no_locals() {
        let whole = object(&[&[60_000]]);
        assert!(too_many(&whole));
        for end in 0..whole.len() {
            assert_eq!(most_locals(&whole[..end]), None, "{end}");
        }
        assert_eq!(most_locals(b"\x7fELF"), None);
    }

    #[test]
    fn every_function_but_inlined_helpers_is_optnone() {
        let ir = "\
define internal i32 @\"big(1)\"(ptr nonnull dereferenceable(80) %p0) #0 !dbg !3 {
  ret i32 1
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
        let out = all_optnone(ir);
        let first = "(ptr nonnull dereferenceable(80) %p0) optnone noinline #0 !dbg !3 {";
        assert!(out.contains(first), "{out}");
        assert_eq!(out.matches("optnone").count(), 1, "{out}");
        assert_eq!(out.replace(" optnone noinline", ""), ir);
    }

    #[test]
    fn attributes_start_after_the_parameters() {
        let line = "define void @\"f)\"(ptr align(8) %a, i32 %b) #0 {";
        assert_eq!(after_params(line).map(|i| &line[i..]), Some(" #0 {"));
        assert_eq!(after_params("define void @f"), None);
    }
}
