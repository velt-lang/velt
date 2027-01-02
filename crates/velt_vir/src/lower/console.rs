//! `console.log` / `console.error`. Lines made only of numbers, bools and strings are written
//! piecewise straight to the stream (the fast path: no builder, no allocation), a number in one
//! write with the space or newline after it; any other line is formatted by the shared format
//! glue (glue/format.rs) into one builder and written at once. Standard error has no buffer: each
//! write is one of the OS, and another thread's line could come between two, so a line to it is
//! written piecewise only where it is one piece, or where the program has one thread for good
//! (WebAssembly without `--threads`).

use velt_sema::hir::{self, LitValue, TyId, TyKind};

use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::{cint, unit, FnLower};
use crate::vir::{Operand, Place, Ty, STR_AGG};

/// Initial capacity of a `console.log` line builder: most lines fit without growing.
pub(super) const LINE_CAP: u64 = 64;

impl FnLower<'_, '_> {
    /// Write a literal text to `stream`.
    pub(super) fn write_text(&mut self, stream: &Operand, text: &str) {
        let s = self.str_lit(text);
        let a = self.operand_addr(s, Ty::Agg(STR_AGG));
        self.write_str(stream, a);
    }

    /// `console.log(a, b)`: evaluate every argument first (JS order), then write
    /// `<a> <b>\n` to `stream` (1 = stdout, 2 = stderr). A line to stdout first marks the thread
    /// as having written (std's `stdoutWritten`), so that a hand-off publishes the thread's
    /// buffer before another task can print (#2771).
    pub(super) fn print(&mut self, stream: i128, args: &[hir::Expr]) -> Operand {
        let mut vals = vec![];
        // Reads of fields a constructor may leave unset, which print `undefined` then.
        let soft: Vec<bool> = args.iter().map(|a| self.unset_soft_read(a)).collect();
        for ((a, later), &soft) in args.iter().zip(self.later_each(args)).zip(&soft) {
            // A member of a union that may be `undefined`: the union, which the glue tests.
            if let Some((union, t)) = self.undefined_union_of(a) {
                let p = self.place_expr(union);
                vals.push((Operand::Copy(p), t));
                continue;
            }
            if soft && self.narrowed_path_name(a).is_none() {
                // Through a call's result the glue reads the value: tested (unset_reads.rs).
                self.note_unset_deref(a);
            }
            let t = self.sub(a.ty);
            // What the format glue writes gets a copy if it is frozen (`formatted_input`).
            let formatted = !self.writes_directly(t) && self.option_scalar(t).is_none();
            let v = match formatted.then(|| self.formatted_input(a)).flatten() {
                Some(copy) => copy,
                None => self.expr_held(a, later),
            };
            vals.push((v, t));
        }
        if stream == 1 {
            _ = hooks::stdout_written(self).emit(self);
        }
        let apart = stream == 2 && self.has_other_threads();
        let constant = (stream == 2).then(|| self.constant_line(&vals)).flatten();
        let stream = cint(stream, Ty::U32);
        // A literal format string with specifiers (console_format.rs, #3662).
        let fmt = match (args.first(), vals.first()) {
            (Some(a), Some(_)) if vals.len() > 1 => velt_sema::console_format::literal_text(a)
                .filter(|s| s.contains('%'))
                .map(str::to_string),
            _ => None,
        };
        let vals = match fmt {
            Some(fmt) => match self.print_with_format(&stream, &fmt, vals, apart) {
                Ok(()) => return unit(),
                Err(vals) => vals,
            },
            None => vals,
        };
        let direct = |lw: &Self, t: TyId| lw.writes_directly(t) || lw.option_scalar(t).is_some();
        if let Some(line) = constant {
            self.write_text(&stream, &line);
        } else if vals.iter().all(|&(_, t)| direct(self, t))
            && (!apart || self.is_one_integer(&vals))
        {
            self.print_direct(stream, vals);
        } else {
            self.print_formatted(stream, vals, &soft);
        }
        unit()
    }

    /// Types the fast path writes without the format glue.
    pub(super) fn writes_directly(&self, t: TyId) -> bool {
        matches!(
            self.cx.kind(t),
            TyKind::Int(_)
                | TyKind::Float(_)
                | TyKind::Bool
                | TyKind::Str
                | TyKind::Unit
                | TyKind::Never
                | TyKind::Literal(LitValue::Str(_) | LitValue::Int(..) | LitValue::Bool(_))
        )
    }

    /// Can the program have several threads? Not on WebAssembly, unless built with `--threads`.
    fn has_other_threads(&self) -> bool {
        let target = self.cx.target.trim();
        !super::c_call::wasm32(target) || target.ends_with("-threads")
    }

    /// The line of `vals` when their types say it: literals and `undefined`, or no value at all.
    fn constant_line(&self, vals: &[(Operand, TyId)]) -> Option<String> {
        let words: Option<Vec<String>> = (vals.iter())
            .map(|&(_, t)| match self.cx.kind(t) {
                TyKind::Unit => Some("undefined".to_string()),
                TyKind::Literal(LitValue::Str(s)) => Some(s.to_string()),
                TyKind::Literal(LitValue::Int(it, n)) => Some(super::glue::int_literal_text(it, n)),
                TyKind::Literal(LitValue::Bool(b)) => Some(b.to_string()),
                _ => None,
            })
            .collect();
        words.map(|w| w.join(" ") + "\n")
    }

    /// Is `vals` one integer, written in one write with the newline after it? (Most floats' texts
    /// are made first and written by themselves.)
    fn is_one_integer(&self, vals: &[(Operand, TyId)]) -> bool {
        matches!(vals, [(_, t)] if matches!(self.cx.kind(*t), TyKind::Int(_)))
    }

    fn print_direct(&mut self, stream: Operand, vals: Vec<(Operand, TyId)>) {
        let count = vals.len();
        for (k, (v, t)) in vals.into_iter().enumerate() {
            let end = if k + 1 == count { b'\n' } else { b' ' };
            if let Some((p, n)) = self.option_scalar(t) {
                self.write_option(&stream, v, t, p, n, end);
                continue;
            }
            match self.cx.kind(t) {
                TyKind::Str => {
                    let p = self.operand_addr(v, Ty::Agg(STR_AGG));
                    self.write_str(&stream, p);
                }
                // A diverging argument: the print is unreachable.
                TyKind::Never => {}
                TyKind::Unit => self.write_text(&stream, "undefined"),
                TyKind::Literal(LitValue::Str(s)) => self.write_text(&stream, &s),
                TyKind::Literal(LitValue::Int(it, n)) => {
                    self.write_text(&stream, &super::glue::int_literal_text(it, n))
                }
                TyKind::Literal(LitValue::Bool(b)) => {
                    self.write_text(&stream, if b { "true" } else { "false" })
                }
                TyKind::Bool => self.write_bool(&stream, v),
                // A number is written with the byte after it, in one write.
                _ => {
                    self.write_number(stream.clone(), v, t, end);
                    continue;
                }
            }
            self.write_byte(&stream, end);
        }
        if count == 0 {
            self.write_byte(&stream, b'\n');
        }
    }

    /// A panic while the line in the builder at `bp` (the local `key`) is formatted (a custom
    /// inspect's), which the program catches, frees the builder on its way out (#3558), until
    /// `take_run(key)`.
    pub(super) fn owe_line(&mut self, key: crate::vir::Local, bp: &Operand) {
        let b = bp.clone();
        let free: super::cleanup::Awaited = std::rc::Rc::new(move |lw| lw.str_drop_at(b.clone()));
        self.own_run(key, free.clone(), free);
    }

    /// Format the whole line into one builder, write it, free the builder.
    fn print_formatted(&mut self, stream: Operand, vals: Vec<(Operand, TyId)>, soft: &[bool]) {
        let (key, bp) = self.new_strbuf(LINE_CAP);
        self.owe_line(key, &bp);
        for (k, (v, t)) in vals.into_iter().enumerate() {
            if k > 0 {
                self.push_text(&bp, " ");
            }
            match self.cx.kind(t) {
                TyKind::Never => continue,
                TyKind::Float(_) => {
                    self.push_inspect_float(&bp, v, t);
                    continue;
                }
                _ => {}
            }
            let p = self.place_of(v, t);
            let after = match soft.get(k) == Some(&true) {
                true => Some(self.when_slot_empty(&p, t, |lw| lw.push_text(&bp, "undefined"))),
                false => None,
            };
            self.log_top(&bp, &p, t);
            self.unset_join(after);
        }
        self.push_text(&bp, "\n");
        self.take_run(key);
        self.write_str(&stream, bp.clone());
        self.str_drop_at(bp);
    }

    /// Write the number, string or boolean at `place` (of type `ty`) as `console.log` does, and
    /// the byte `end` after it: a number in one write with it.
    pub(super) fn write_payload(&mut self, stream: &Operand, place: Place, ty: TyId, end: u8) {
        match self.cx.kind(ty) {
            TyKind::Str => {
                let a = self.addr(place);
                self.write_str(stream, a);
            }
            TyKind::Bool => {
                let v = Operand::Copy(place);
                self.write_bool(stream, v);
            }
            _ => return self.write_number(stream.clone(), Operand::Copy(place), ty, end),
        }
        self.write_byte(stream, end);
    }

    /// A number in JS formatting and the byte after it, through std's writers
    /// (std/lang/hooks/number_text.velt, number_write.velt).
    pub(super) fn write_number(&mut self, stream: Operand, v: Operand, t: TyId, end: u8) {
        let (s, from) = (ty::U32::arg(stream), self.cx.ty(t));
        let e = ty::U8::arg(cint(end as i128, Ty::U8));
        let c = Construct::Format;
        match self.cx.kind(t) {
            TyKind::Float(_) => {
                let v = ty::F64::arg(self.float_as_f64(v, t));
                _ = hooks::number_write(self, Construct::WriteFloat, s, v, e).emit(self);
            }
            TyKind::Int(it) if !it.is_signed() => {
                let v = self.cast_to(v, from, Ty::U64);
                _ = hooks::uint_write(self, c, s, ty::U64::arg(v), e).emit(self);
            }
            _ => {
                let v = self.cast_to(v, from, Ty::I64);
                _ = hooks::int_write(self, c, s, ty::I64::arg(v), e).emit(self);
            }
        }
    }
}
