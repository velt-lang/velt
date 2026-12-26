//! The relocation kinds of the targets Velt has, as numbers that stay the same when Cranelift's
//! enum changes.

use cranelift_codegen::binemit::Reloc;

const KINDS: [(u8, Reloc); 21] = [
    (0, Reloc::Abs4),
    (1, Reloc::Abs8),
    (2, Reloc::X86PCRel4),
    (3, Reloc::X86CallPCRel4),
    (4, Reloc::X86CallPLTRel4),
    (5, Reloc::X86GOTPCRel4),
    (6, Reloc::X86SecRel),
    (7, Reloc::Arm64Call),
    (8, Reloc::ElfX86_64TlsGd),
    (9, Reloc::MachOX86_64Tlv),
    (10, Reloc::MachOAarch64TlsAdrPage21),
    (11, Reloc::MachOAarch64TlsAdrPageOff12),
    (12, Reloc::Aarch64TlsDescAdrPage21),
    (13, Reloc::Aarch64TlsDescLd64Lo12),
    (14, Reloc::Aarch64TlsDescAddLo12),
    (15, Reloc::Aarch64TlsDescCall),
    (16, Reloc::Aarch64AdrGotPage21),
    (17, Reloc::Aarch64AdrPrelPgHi21),
    (18, Reloc::Aarch64AddAbsLo12Nc),
    (19, Reloc::Aarch64Ld64GotLo12Nc),
    (20, Reloc::Arm32Call),
];

pub(super) fn number(kind: Reloc) -> Option<u8> {
    KINDS.iter().find(|(_, k)| *k == kind).map(|(n, _)| *n)
}

pub(super) fn kind(number: u8) -> Option<Reloc> {
    KINDS.iter().find(|(n, _)| *n == number).map(|(_, k)| *k)
}
