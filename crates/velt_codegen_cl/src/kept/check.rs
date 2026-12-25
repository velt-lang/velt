//! Whether a [`Code`] holds together: what a reader asks before it lets a build leave out the
//! function's VIR, so that a damaged one is compiled again instead.

use cranelift_codegen::binemit::Reloc;

use super::{Code, CodeType, Target};
use crate::debug_info::unit::check;

impl Code {
    /// `Err`: what is wrong. It says nothing about the code being right for a program
    /// (`KeptCode`), or about bytes changed in place, which a checksum finds.
    pub fn check(&self) -> Result<(), String> {
        let size = self.bytes.len();
        if size == 0 || !aligned(self.align) {
            return Err(format!("{size} bytes, aligned to {}", self.align));
        }
        if self.shape == 0 || self.shapes.len() != self.symbols.len() {
            return Err("symbols without their shapes".into());
        }
        for r in &self.relocs {
            let kind = super::reloc_kind::kind(r.kind);
            let kind = kind.ok_or_else(|| format!("relocation kind {}", r.kind))?;
            let width = if kind == Reloc::Abs8 { 8 } else { 4 };
            inside(r.at, width, size)?;
            self.target(&r.target, self.data.len())?;
        }
        for (i, d) in self.data.iter().enumerate() {
            if !aligned(d.align) {
                return Err(format!("a constant aligned to {}", d.align));
            }
            for (at, t) in &d.relocs {
                inside(*at, 8, d.bytes.len())?;
                // Defined in order: one refers to those before it, and to nothing in code.
                self.target(t, i)?;
                if matches!(t, Target::Own(_) | Target::Lib(_) | Target::Known(_)) {
                    return Err(format!("{t:?} in a constant"));
                }
            }
        }
        for s in &self.shared {
            let word = !s.import && s.id.is_some();
            if (word && !matches!(s.bytes.len(), 1 | 2 | 4 | 8))
                || (s.import && s.symbol.is_none())
                || (!s.import && !aligned(s.align))
            {
                return Err(format!("a shared static of {} bytes", s.bytes.len()));
            }
        }
        let (sites, returns) = (self.sites.iter(), self.pad_returns.iter());
        for at in sites.flat_map(|&(a, b)| [a, b]).chain(returns.copied()) {
            // A call that ends the code returns to its end.
            inside(at, 0, size)?;
        }
        super::into::unwind(self)?;
        if let Some(lines) = &self.lines {
            let (files, types) = (lines.files.len(), lines.types.len());
            for part in [&lines.sequence, &lines.entry, &lines.ranges] {
                check(part, files, types, lines.ranges.bytes.len())?;
            }
        }
        Ok(())
    }

    /// `t`, of which only the first `data` constants are there yet.
    fn target(&self, t: &Target, data: usize) -> Result<(), String> {
        match t {
            Target::Own(at) => inside(*at, 0, self.bytes.len()),
            Target::Symbol(n) => index(*n, self.symbols.len()),
            Target::Data(n) => index(*n, data),
            Target::Shared(n) => index(*n, self.shared.len()),
            Target::Table(n) => index(*n, self.tables.len()),
            Target::Lib(name) => (name.parse::<cranelift_codegen::ir::LibCall>().map(drop))
                .map_err(|()| format!("no function `{name}`")),
            Target::Known(name) => (name.parse::<cranelift_codegen::ir::KnownSymbol>().map(drop))
                .map_err(|()| format!("no linker symbol `{name}`")),
        }
    }
}

impl CodeType {
    /// [`Code::check`] of a type.
    pub fn check(&self) -> Result<(), String> {
        let open = |h: &super::Hole| matches!(h, super::Hole::Address(_) | super::Hole::File(_));
        if self.entry.bytes.is_empty() || self.entry.holes.iter().any(|(_, h)| open(h)) {
            return Err("a type of nothing or of code".into());
        }
        check(&self.entry, 0, self.types.len(), 0)
    }
}

fn aligned(align: u32) -> bool {
    align.is_power_of_two()
}

/// `width` bytes at `at`, of `size`.
fn inside(at: u32, width: u64, size: usize) -> Result<(), String> {
    match u64::from(at) + width <= size as u64 {
        true => Ok(()),
        false => Err(format!("{at} is past the end, {size}")),
    }
}

fn index(n: u32, len: usize) -> Result<(), String> {
    match (n as usize) < len {
        true => Ok(()),
        false => Err(format!("{n} of a list of {len}")),
    }
}
