//! What the JS glue calls in a browser module besides its start: the turns of a program that runs tasks
//! (std/lang/hooks/sched_host.velt) and std's functions for host functions' strings and bytes
//! (std/host/rt.velt). Each is an export, so the linker keeps it with all it calls: the whole executor
//! in any program that links std's object of it, the building of strings in nearly all, where std reads
//! its settings with a host function that passes one. The glue calls them only for a module that
//! imports something of its own which leads to that, so a release link adds them only then. What a host
//! function passes the module says (velt_vir `vir/host.rs`, the section `velt.host`).

/// The section with a line for each host function: module, name, parameters, result, tab-separated.
const MANIFEST: &[u8] = b"velt.host";

/// The turns: the next one, and the one that a promise of the host's settles for.
const TURN: &str = "velt_turn";
const SETTLE: &str = "velt_settle";
/// The glue's host functions for them (`crates/veltc/js/velt_web.mjs`), and the one that takes what a
/// promise settled with.
const TURNS: &str = "velt:turns";
const TAKE: &str = "take";

/// The exports that not every module needs.
pub(crate) const ASKED: [&str; 7] = [
    TURN,
    SETTLE,
    "velt_host_str_ptr",
    "velt_host_str_len",
    "velt_host_alloc",
    "velt_host_str_new",
    "velt_host_bytes_new",
];

/// Those of [`ASKED`] that the glue calls for `module`, by what it imports: all for one that can't be
/// read.
pub(crate) fn needed(module: &[u8]) -> Vec<&'static str> {
    let Some((imports, manifest)) = read(module) else {
        return ASKED.to_vec();
    };
    let mut needed = vec![];
    if imports.iter().any(|(host, _)| *host == TURNS) {
        needed.push(TURN);
    }
    if imports.contains(&(TURNS, TAKE)) {
        needed.push(SETTLE);
    }
    for line in manifest.lines() {
        let mut parts = line.split('\t');
        let (Some(host), Some(name), Some(params), Some(ret)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return ASKED.to_vec();
        };
        if !imports.contains(&(host, name)) {
            continue;
        }
        if params.split(',').any(|p| p == "str") {
            needed.extend(["velt_host_str_ptr", "velt_host_str_len"]);
        }
        // A promise that is rejected has the texts of its error.
        let later = ret.strip_prefix("async:");
        let value = later.unwrap_or(ret);
        if value == "str" || later.is_some() {
            needed.extend(["velt_host_alloc", "velt_host_str_new"]);
        }
        if value == "bytes" {
            needed.extend(["velt_host_alloc", "velt_host_bytes_new"]);
        }
    }
    needed
}

/// The functions a module imports, `(module, name)`, and its manifest.
type Read<'m> = (Vec<(&'m str, &'m str)>, String);

fn read(module: &[u8]) -> Option<Read<'_>> {
    let mut at = Reader(module.strip_prefix(b"\0asm\x01\0\0\0")?);
    let (mut imports, mut manifest) = (vec![], String::new());
    while !at.0.is_empty() {
        let id = at.byte()?;
        let mut section = Reader(at.bytes()?);
        match id {
            0 if section.bytes()? == MANIFEST => {
                manifest.push_str(std::str::from_utf8(section.0).ok()?);
            }
            2 => {
                for _ in 0..section.number()? {
                    let of = (section.text()?, section.text()?);
                    if section.import()? {
                        imports.push(of);
                    }
                }
            }
            _ => {}
        }
    }
    Some((imports, manifest))
}

/// What is left of a module or a section.
struct Reader<'m>(&'m [u8]);

impl<'m> Reader<'m> {
    fn byte(&mut self) -> Option<u8> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*first)
    }

    /// An unsigned LEB128 number.
    fn number(&mut self) -> Option<u64> {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            n |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(n);
            }
        }
        None
    }

    fn bytes(&mut self) -> Option<&'m [u8]> {
        let n = usize::try_from(self.number()?).ok()?;
        let (taken, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(taken)
    }

    fn text(&mut self) -> Option<&'m str> {
        std::str::from_utf8(self.bytes()?).ok()
    }

    /// Passes what an import is; is it a function?
    fn import(&mut self) -> Option<bool> {
        let kind = self.byte()?;
        match kind {
            0 => drop(self.number()?),
            // A table's element type and a memory: the limits, a maximum if the flags say so.
            1 | 2 => {
                if kind == 1 {
                    self.byte()?;
                }
                let flags = self.byte()?;
                self.number()?;
                if flags & 1 != 0 {
                    self.number()?;
                }
            }
            // A global's type and whether it changes.
            3 => {
                self.byte()?;
                self.byte()?;
            }
            _ => return None,
        }
        Some(kind == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sized(bytes: &[u8]) -> Vec<u8> {
        [&[u8::try_from(bytes.len()).unwrap()], bytes].concat()
    }

    /// A module that imports a shared memory and the functions `imports`, with `manifest`.
    fn module(imports: &[(&str, &str)], manifest: &str) -> Vec<u8> {
        let mut all = vec![u8::try_from(imports.len()).unwrap() + 1];
        let limits = vec![2, 3, 0x80, 4, 0x80, 0x80, 2];
        all.extend([sized(b"env"), sized(b"memory"), limits].concat());
        for (host, name) in imports {
            all.extend([sized(host.as_bytes()), sized(name.as_bytes()), vec![0, 0]].concat());
        }
        let section = [sized(MANIFEST), manifest.as_bytes().to_vec()].concat();
        let parts = [vec![2], sized(&all), vec![0], sized(&section)];
        [b"\0asm\x01\0\0\0".to_vec(), parts.concat()].concat()
    }

    fn of(imports: &[(&str, &str)], manifest: &str) -> Vec<&'static str> {
        let out = needed(&module(imports, manifest));
        ASKED.into_iter().filter(|e| out.contains(e)).collect()
    }

    #[test]
    fn what_the_imported_host_functions_pass_says_which_are_needed() {
        let of = |params: &str, ret: &str| of(&[("m", "f")], &format!("m\tf\t{params}\t{ret}\n"));
        assert!(of("u32,f64,bytes,rbytes,ref?", "void").is_empty());
        assert_eq!(of("u32,str", "bool"), ASKED[2..4]);
        assert_eq!(of("", "str"), ASKED[4..6]);
        assert_eq!(of("", "bytes"), [ASKED[4], ASKED[6]]);
        assert_eq!(of("", "async:void"), ASKED[4..6]);
        assert_eq!(of("str", "async:bytes"), ASKED[2..]);
    }

    #[test]
    fn one_that_is_not_imported_any_more_needs_none() {
        let manifest = "m\tget\tstr\tstr\nm\tnow\t\tf64\n";
        assert!(of(&[("m", "now")], manifest).is_empty());
        assert_eq!(of(&[("m", "now"), ("m", "get")], manifest), ASKED[2..6]);
    }

    #[test]
    fn a_program_of_tasks_has_its_turns() {
        assert_eq!(of(&[(TURNS, "hosted"), (TURNS, "done")], ""), [TURN]);
        assert_eq!(of(&[(TURNS, "hosted"), (TURNS, TAKE)], ""), [TURN, SETTLE]);
    }

    #[test]
    fn a_module_that_cannot_be_read_needs_all() {
        let whole = module(&[("m", "f")], "m\tf\t\tvoid\n");
        assert!(needed(&whole).is_empty());
        for cut in [0, 7, 9, 20, whole.len() - 1] {
            assert_eq!(needed(&whole[..cut]), ASKED, "{cut}");
        }
        assert_eq!(needed(&module(&[("m", "f")], "m\tf\n")), ASKED);
    }
}
