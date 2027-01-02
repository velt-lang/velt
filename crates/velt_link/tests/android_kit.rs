//! A program for Android, linked with a kit built here: what bionic's loader asks of an executable,
//! read from the file. (That it runs takes an Android.)

use std::path::{Path, PathBuf};
use std::process::Command;

use object::read::elf::{ElfFile64, FileHeader, ProgramHeader};
use object::{elf, Endianness, Object, ObjectSection};
use velt_link::kit::{self, android};

const MAIN: &str = "\
extern int *__errno(void);
extern double fmod(double, double);
extern char **environ;
static __thread int counter = 7;
int touch(int by) { return counter += by; }
int main(int argc, char **argv) {
    counter += *__errno() + (int)fmod(argc, 3) + (environ == 0);
    return counter;
}
";

/// The directory of a test, removed when it ends.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn compile(dir: &Path, triple: &str) -> Option<PathBuf> {
    let clang = std::env::var_os("VELT_CLANG").unwrap_or_else(|| "clang".into());
    let source = dir.join("main.c");
    std::fs::write(&source, MAIN).unwrap();
    let object = dir.join("main.o");
    let run = Command::new(clang)
        .arg(format!("--target={triple}{}", android::API_LEVEL))
        .args(["-c", "-O1", "-fPIC", "-ffreestanding", "-o"])
        .args([&object, &source])
        .output()
        .ok()?;
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    Some(object)
}

#[test]
fn an_android_program_is_what_its_loader_takes() {
    let Some(lld) = velt_link::bundled::find_lld() else {
        eprintln!("skipped: no rust-lld");
        return;
    };
    for triple in ["x86_64-linux-android", "aarch64-linux-android"] {
        let name = format!("velt-android-{}-{triple}", std::process::id());
        let dir = Dir(std::env::temp_dir().join(name));
        std::fs::create_dir_all(&dir.0).unwrap();
        let Some(object) = compile(&dir.0, triple) else {
            eprintln!("skipped: no clang");
            return;
        };
        let kit_dir = dir.0.join("kit");
        kit::build::build(&kit::build::Options {
            target: triple,
            out: &kit_dir,
            lld: &lld,
            cc: kit::build::c_compiler(),
            runtime: None,
        })
        .unwrap();
        let bundled = velt_link::bundled::Bundled {
            lld: lld.clone(),
            kit: kit::Kit::open(&kit_dir, triple).unwrap(),
        };
        // An archive with nothing in it stands for the runtime.
        let runtime = dir.0.join("libvelt_support.a");
        std::fs::write(&runtime, "!<arch>\n").unwrap();
        let output = dir.0.join("program");
        let objects = [object];
        let request = |output| velt_link::LinkRequest {
            target: triple,
            objects: &objects,
            runtime_lib: &runtime,
            output,
            release: false,
            native: &[],
            c_libs: &[],
            library: None,
        };
        velt_link::link_bundled(&request(&output), &bundled).unwrap();
        check(&std::fs::read(&output).unwrap(), triple);
        let library = dir.0.join("libapp.so");
        let exports = dir.0.join("exports");
        std::fs::write(&exports, "{ global: touch; local: *; };\n").unwrap();
        velt_link::link_bionic_library(&request(&library), &bundled, &exports).unwrap();
        check_library(&std::fs::read(&library).unwrap(), triple);
    }
}

/// What holds for a program and for a library: pages of 16 KB.
fn check_pages(bytes: &[u8], triple: &str) {
    let file = ElfFile64::<Endianness>::parse(bytes).unwrap();
    let e = file.endian();
    let segments = file.elf_header().program_headers(e, bytes).unwrap();
    let of = |kind| segments.iter().filter(move |p| p.p_type(e) == kind);
    for load in of(elf::PT_LOAD) {
        let align = load.p_align(e);
        assert!(
            align >= u64::from(android::MAX_PAGE_SIZE),
            "{triple}: {align}"
        );
    }
    // What is read-only once the file is loaded ends with a page, or with its segment: the loader
    // protects whole pages.
    let relro = of(elf::PT_GNU_RELRO).next().unwrap();
    let end = relro.p_vaddr(e) + relro.p_memsz(e);
    let ends = |p: &elf::ProgramHeader64<Endianness>| p.p_vaddr(e) + p.p_memsz(e) == end;
    assert!(
        end % u64::from(android::MAX_PAGE_SIZE) == 0 || of(elf::PT_LOAD).any(ends),
        "{triple}: {end:#x}"
    );
}

/// A library exports what it is asked to, and its thread data is found when it is loaded: a distance
/// from the thread pointer (TPOFF) is what bionic refuses in a library loaded later.
fn check_library(bytes: &[u8], triple: &str) {
    check_pages(bytes, triple);
    let file = ElfFile64::<Endianness>::parse(bytes).unwrap();
    let exports = file.exports().unwrap();
    let names: Vec<&[u8]> = exports.iter().map(|e| e.name()).collect();
    assert_eq!(names, [b"touch"], "{triple}");
    let fixed = match triple.starts_with("x86_64") {
        true => elf::R_X86_64_TPOFF64,
        false => elf::R_AARCH64_TLS_TPREL,
    };
    for (_, relocation) in file.dynamic_relocations().unwrap() {
        let object::RelocationFlags::Elf { r_type } = relocation.flags() else {
            continue;
        };
        assert_ne!(r_type, fixed, "{triple}");
    }
}

fn check(bytes: &[u8], triple: &str) {
    check_pages(bytes, triple);
    let file = ElfFile64::<Endianness>::parse(bytes).unwrap();
    let e = file.endian();
    let header = file.elf_header();
    assert_eq!(
        header.e_type(e),
        elf::ET_DYN,
        "{triple}: position independent"
    );
    let segments = header.program_headers(e, bytes).unwrap();
    let of = |kind| segments.iter().filter(move |p| p.p_type(e) == kind);
    let loader = of(elf::PT_INTERP).next().unwrap().data(e, bytes).unwrap();
    assert_eq!(loader.strip_suffix(b"\0"), Some(android::LOADER.as_bytes()));
    // bionic's own slots behind the thread pointer, on arm64.
    let tls = of(elf::PT_TLS).next().unwrap().p_align(e);
    assert!(triple.starts_with("x86_64") || tls >= 64, "{triple}: {tls}");
    let note = file.section_by_name(".note.android.ident").unwrap();
    let level = note.data().unwrap()[20..24].try_into().unwrap();
    assert_eq!(u32::from_le_bytes(level), android::API_LEVEL, "{triple}");
    let imports = file.imports().unwrap();
    let has = |lib: &[u8], name: &[u8]| {
        imports
            .iter()
            .any(|i| i.name() == name && (lib.is_empty() || i.library() == lib))
    };
    assert!(has(b"", b"__errno") && has(b"", b"fmod"), "{triple}");
    assert!(has(b"", b"__libc_init") && !has(b"", b"__libc_start_main"));
    // Data of bionic's is read where it is: the kit knows no size to copy.
    let copies = file.dynamic_relocations().into_iter().flatten();
    for (_, relocation) in copies {
        let object::RelocationFlags::Elf { r_type } = relocation.flags() else {
            continue;
        };
        assert!(r_type != elf::R_X86_64_COPY || !triple.starts_with("x86_64"));
        assert!(r_type != elf::R_AARCH64_COPY || triple.starts_with("x86_64"));
    }
}
