//! The DLLs a Windows image imports from, read from its file (the PE import directory), for
//! [`crate::hook_libraries`]: a hook library imports the runtime's symbols from the executable
//! that linked it (velt_link `hook_library.rs`), and one that names another executable would make
//! the loader load that executable as a second image, whose code then runs uninitialized.

/// The module names of `image`'s import descriptors, in order; `None` when it is not a PE image
/// this reads (truncated, or no import directory where its headers say).
pub(crate) fn imported_modules(image: &[u8]) -> Option<Vec<String>> {
    let u16_at = |at: usize| -> Option<usize> {
        let b = image.get(at..at + 2)?;
        Some(usize::from(u16::from_le_bytes([b[0], b[1]])))
    };
    let u32_at = |at: usize| -> Option<usize> {
        let b = image.get(at..at + 4)?;
        usize::try_from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok()
    };
    if image.get(..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(0x3c)?;
    if image.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let coff = pe + 4;
    let sections = u16_at(coff + 2)?;
    let optional = coff + 20;
    let optional_size = u16_at(coff + 16)?;
    // PE32+ (64-bit) or PE32: where the data directories start, and how many there are.
    let (count_at, dirs_at) = match u16_at(optional)? {
        0x20b => (optional + 108, optional + 112),
        0x10b => (optional + 92, optional + 96),
        _ => return None,
    };
    if u32_at(count_at)? < 2 {
        return Some(vec![]);
    }
    let imports = u32_at(dirs_at + 8)?;
    if imports == 0 {
        return Some(vec![]);
    }
    let table = optional + optional_size;
    // The file offset of address `rva`, through the section that holds it.
    let offset = |rva: usize| -> Option<usize> {
        (0..sections).find_map(|i| {
            let s = table + 40 * i;
            let (size, va) = (u32_at(s + 8)?, u32_at(s + 12)?);
            let (raw_size, raw) = (u32_at(s + 16)?, u32_at(s + 20)?);
            (va <= rva && rva < va + size.max(raw_size)).then(|| rva - va + raw)
        })
    };
    let mut at = offset(imports)?;
    let mut names = Vec::new();
    loop {
        let name = u32_at(at + 12)?;
        if name == 0 {
            return Some(names);
        }
        let start = offset(name)?;
        let len = image.get(start..)?.iter().position(|&b| b == 0)?;
        names.push(String::from_utf8_lossy(&image[start..start + len]).into_owned());
        at += 20;
    }
}

/// The first executable (a `.exe` module) `image` imports from that is not `host` (the running
/// executable's file name; names compared without case, as the loader does), if any.
pub(crate) fn foreign_executable(image: &[u8], host: &str) -> Option<String> {
    let modules = imported_modules(image)?;
    modules
        .into_iter()
        .find(|m| m.to_ascii_lowercase().ends_with(".exe") && !m.eq_ignore_ascii_case(host))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PE32+ image with one section at address 0x1000 (file offset 0x200) holding an import
    /// directory of the modules `names`.
    fn image(names: &[&str]) -> Vec<u8> {
        let mut b = vec![0u8; 0x400];
        b[..2].copy_from_slice(b"MZ");
        b[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        b[0x80..0x84].copy_from_slice(b"PE\0\0");
        let coff = 0x84;
        b[coff + 2..coff + 4].copy_from_slice(&1u16.to_le_bytes());
        b[coff + 16..coff + 18].copy_from_slice(&240u16.to_le_bytes());
        let optional = coff + 20;
        b[optional..optional + 2].copy_from_slice(&0x20bu16.to_le_bytes());
        b[optional + 108..optional + 112].copy_from_slice(&16u32.to_le_bytes());
        // The import directory at the section's start.
        b[optional + 120..optional + 124].copy_from_slice(&0x1000u32.to_le_bytes());
        let section = optional + 240;
        b[section + 8..section + 12].copy_from_slice(&0x200u32.to_le_bytes());
        b[section + 12..section + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        b[section + 16..section + 20].copy_from_slice(&0x200u32.to_le_bytes());
        b[section + 20..section + 24].copy_from_slice(&0x200u32.to_le_bytes());
        // Descriptors (20 bytes each, then a zero one), the names after them.
        let mut name_at = 0x100;
        for (i, n) in names.iter().enumerate() {
            let d = 0x200 + 20 * i;
            b[d + 12..d + 16].copy_from_slice(&(0x1000 + name_at as u32).to_le_bytes());
            b[0x200 + name_at..0x200 + name_at + n.len()].copy_from_slice(n.as_bytes());
            name_at += n.len() + 1;
        }
        b
    }

    #[test]
    fn the_imported_modules_are_read_in_order() {
        let names = ["velt.exe", "KERNEL32.dll", "ucrtbase.dll"];
        assert_eq!(imported_modules(&image(&names)).unwrap(), names);
        assert_eq!(imported_modules(&image(&[])).unwrap(), Vec::<String>::new());
    }

    /// A library that imports from another executable is told apart, whatever the case of the
    /// names; one importing from the running one, or from DLLs only, is not.
    #[test]
    fn an_import_from_another_executable_is_found() {
        let lib = image(&["veltx.exe", "KERNEL32.dll"]);
        assert_eq!(
            foreign_executable(&lib, "velt.exe").as_deref(),
            Some("veltx.exe")
        );
        assert_eq!(foreign_executable(&lib, "VELTX.EXE"), None);
        assert_eq!(foreign_executable(&image(&["VELT.exe"]), "velt.exe"), None);
        assert_eq!(
            foreign_executable(&image(&["KERNEL32.dll"]), "velt.exe"),
            None
        );
    }

    /// Anything else reads as no image: the loader then decides.
    #[test]
    fn a_damaged_image_reads_as_none() {
        let lib = image(&["veltx.exe"]);
        assert_eq!(imported_modules(&lib[..0x100]), None);
        assert_eq!(imported_modules(b"not an image"), None);
        let mut no_pe = lib.clone();
        no_pe[0x80] = b'X';
        assert_eq!(imported_modules(&no_pe), None);
        assert_eq!(foreign_executable(&lib[..0x210], "velt.exe"), None);
    }
}
