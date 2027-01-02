//! The ready objects of a program as one file: an archive (`ar`), which every linker takes as it takes
//! objects, and of which it reads the members whose function something names.

use crate::target::Os;

/// An object and the symbol (as the object has it) that it is there for.
pub(crate) struct Member {
    pub symbol: String,
    pub object: Vec<u8>,
}

const MAGIC: &[u8] = b"!<arch>\n";
/// How long a member's header is.
const HEADER: usize = 60;

/// `members` as an archive in the form of `os`'s linkers, with an index of their symbols.
pub(crate) fn of(mut members: Vec<Member>, os: Os) -> Vec<u8> {
    let apple = os == Os::Darwin;
    if apple {
        // `__.SYMDEF SORTED` is in the order of the names.
        members.sort_by(|a, b| a.symbol.cmp(&b.symbol));
    }
    let names: usize = members.iter().map(|m| m.symbol.len() + 1).sum();
    let index = match apple {
        true => 4 + 8 * members.len() + 4 + names.next_multiple_of(8),
        false => 4 + 4 * members.len() + names,
    };
    // Apple's members start, after their name, at a multiple of 8.
    let long = if apple { 20 } else { 0 };
    let mut at = MAGIC.len() + HEADER + long + padded(index, apple);
    let mut starts = Vec::with_capacity(members.len());
    for m in &members {
        starts.push(at as u32);
        at += HEADER + long + padded(m.object.len(), apple);
    }
    let mut out = Vec::with_capacity(at);
    out.extend_from_slice(MAGIC);
    if apple {
        header(&mut out, "#1/20", long + padded(index, apple));
        out.extend_from_slice(b"__.SYMDEF SORTED\0\0\0\0");
        out.extend_from_slice(&(8 * members.len() as u32).to_le_bytes());
        let mut name = 0u32;
        for (m, start) in members.iter().zip(&starts) {
            out.extend_from_slice(&name.to_le_bytes());
            out.extend_from_slice(&start.to_le_bytes());
            name += m.symbol.len() as u32 + 1;
        }
        out.extend_from_slice(&(names.next_multiple_of(8) as u32).to_le_bytes());
    } else {
        header(&mut out, "/", index);
        out.extend_from_slice(&(members.len() as u32).to_be_bytes());
        starts
            .iter()
            .for_each(|s| out.extend_from_slice(&s.to_be_bytes()));
    }
    for m in &members {
        out.extend_from_slice(m.symbol.as_bytes());
        out.push(0);
    }
    pad(&mut out, apple);
    for (n, m) in members.iter().enumerate() {
        debug_assert_eq!(out.len(), starts[n] as usize);
        if apple {
            header(&mut out, "#1/20", long + padded(m.object.len(), apple));
            out.extend_from_slice(format!("{:\0<20}", format!("{n}.o")).as_bytes());
        } else {
            header(&mut out, &format!("{n}.o/"), m.object.len());
        }
        out.extend_from_slice(&m.object);
        pad(&mut out, apple);
    }
    out
}

/// A member's header. (No time and no owner: the same bytes in every build.)
fn header(out: &mut Vec<u8>, name: &str, size: usize) {
    let line = format!("{name:<16}{:<12}{:<6}{:<6}{:<8}{size:<10}`\n", 0, 0, 0, 644);
    out.extend_from_slice(line.as_bytes());
}

fn padded(len: usize, apple: bool) -> usize {
    len.next_multiple_of(if apple { 8 } else { 2 })
}

fn pad(out: &mut Vec<u8>, apple: bool) {
    // (`MAGIC` and a header with Apple's name are 8 and 80 long.)
    let to = if apple { 8 } else { 2 };
    while !out.len().is_multiple_of(to) {
        out.push(if apple { 0 } else { b'\n' });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use object::read::archive::ArchiveFile;

    /// Each linker's form is read back with its members whole and its index naming them; lengths and names
    /// of every remainder, for what is padded.
    #[test]
    fn members_are_found_by_their_symbols() {
        for os in [Os::Linux, Os::Darwin, Os::Windows] {
            for count in 0..5 {
                let member = |n: usize| Member {
                    symbol: format!("f{}", "x".repeat((7 * n + count) % 9)) + &n.to_string(),
                    object: vec![n as u8 + 1; 11 * n + count],
                };
                let bytes = of((0..count).map(member).collect(), os);
                assert_eq!(bytes, of((0..count).map(member).collect(), os));
                let file = ArchiveFile::parse(&bytes[..]).unwrap();
                let mut found: Vec<(String, Vec<u8>)> = vec![];
                for symbol in file.symbols().unwrap().into_iter().flatten() {
                    let symbol = symbol.unwrap();
                    let at = file.member(symbol.offset()).unwrap();
                    let name = String::from_utf8(symbol.name().to_vec()).unwrap();
                    found.push((name, at.data(&bytes[..]).unwrap().to_vec()));
                }
                found.sort();
                let mut all: Vec<_> = (0..count).map(member).collect();
                all.sort_by(|a, b| a.symbol.cmp(&b.symbol));
                assert_eq!(found.len(), count, "{os:?}");
                for (m, (name, mut object)) in all.iter().zip(found) {
                    // (Apple's members are padded inside.)
                    object.truncate(m.object.len());
                    assert_eq!((&m.symbol, &m.object), (&name, &object), "{os:?}");
                }
            }
        }
    }
}
