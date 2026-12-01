//! Emulation of the `velt_rt` functions from rt_abi.md on the interpreter's memory. Heap strings
//! are tracked so tests can detect leaks, double frees and frees of static data.

use super::Interp;

/// What `console.log` prints for a number: `-0` is `-0`, else [`js_num`].
pub(super) fn inspect_num(v: f64) -> String {
    if v == 0.0 && v.is_sign_negative() {
        return "-0".into();
    }
    js_num(v)
}

/// JS `Number.prototype.toString` (enough for the tests: shortest round-trip, exponent form
/// outside `[1e-6, 1e21)`).
pub(super) fn js_num(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    if v == 0.0 {
        return "0".into();
    }
    if !(1e-6..1e21).contains(&v.abs()) {
        let s = format!("{v:e}");
        let (m, e) = s.split_at(s.find('e').unwrap_or(s.len()));
        let e = &e[1..];
        return if e.starts_with('-') {
            format!("{m}e{e}")
        } else {
            format!("{m}e+{e}")
        };
    }
    format!("{v}")
}

/// `velt_rt_math_*` (round = JS `Math.round`: half toward +infinity).
fn math(sym: &str, x: f64) -> f64 {
    match sym {
        "velt_rt_math_sqrt" => x.sqrt(),
        "velt_rt_math_floor" => x.floor(),
        "velt_rt_math_ceil" => x.ceil(),
        "velt_rt_math_trunc" => x.trunc(),
        "velt_rt_math_fabs" => x.abs(),
        "velt_rt_math_round" => {
            let f = x.floor();
            if x - f >= 0.5 {
                f + 1.0
            } else {
                f
            }
        }
        other => panic!("interp: unknown extern {other}"),
    }
}

impl Interp<'_> {
    pub(super) fn str_header(&mut self, a: u64) -> (u64, u64, u64) {
        (
            self.read_u64(a),
            self.read_u64(a + 8),
            self.read_u64(a + 16),
        )
    }

    /// The heap buffer the string at `a` owns: `None` for the static form (`w2 == 0`) and the
    /// inline one (byte 23 at least `0x80`: `w2`'s sign bit, rt_abi.md), which std's
    /// `strAsciiWords` makes (integers as text, velt/lang/number/integer).
    pub(super) fn str_heap(&mut self, a: u64) -> Option<u64> {
        let (p, _, w2) = self.str_header(a);
        ((w2 as i64) > 0).then_some(p)
    }

    /// The bytes of the string at `a` (static or heap form: `w1` is `units << 32 | len`; inline:
    /// the bytes themselves, byte 23 is `0x80 | len`).
    pub(super) fn str_bytes(&mut self, a: u64) -> Vec<u8> {
        let (p, w1, w2) = self.str_header(a);
        if (w2 as i64) < 0 {
            let len = (w2 >> 56) & 0x1f;
            return self.read_bytes(a, len as usize);
        }
        let len = w1 & 0xffff_ffff;
        if len == 0 {
            return vec![];
        }
        self.read_bytes(p, len as usize)
    }

    pub(super) fn str_text(&mut self, a: u64) -> String {
        String::from_utf8(self.str_bytes(a)).expect("interp: string is not UTF-8")
    }

    /// The bytes of the NUL-terminated C string at `a`, without the NUL.
    fn c_string(&mut self, a: u64) -> Vec<u8> {
        let mut out = vec![];
        let mut at = a;
        loop {
            let b = self.read_bytes(at, 1)[0];
            if b == 0 {
                return out;
            }
            out.push(b);
            at += 1;
        }
    }

    /// Write a new heap-owned string (`cap > 0`) to `out`.
    pub(super) fn new_str(&mut self, out: u64, bytes: &[u8]) {
        let p = self.heap_alloc(bytes.len() as u64);
        self.write_bytes(p, bytes);
        self.write_bytes(out, &p.to_le_bytes());
        let text = std::str::from_utf8(bytes).expect("interp: string is not UTF-8");
        let units = text.encode_utf16().count() as u64;
        let w1 = (units << 32) | bytes.len() as u64;
        self.write_bytes(out + 8, &w1.to_le_bytes());
        self.write_bytes(out + 16, &(bytes.len().max(1) as u64).to_le_bytes());
    }

    /// A call of std's stdout hooks (std/lang/hooks/stdout.velt), which the interpreter does
    /// itself instead of running std's writer (its buffers and OS calls): the writers print to
    /// the interpreter's streams, the flushes have nothing to do. `None` for any other function.
    pub(super) fn stdout_hook(&mut self, symbol: &str, args: &[super::V]) -> Option<super::V> {
        let name = symbol.strip_prefix("_V3stdP4langP5hooksP6stdoutN")?;
        let name = name.trim_start_matches(|c: char| c.is_ascii_digit());
        match name {
            "writeStr" => {
                let s = self.str_text(args[1].s());
                self.out(args[0].s(), &s);
            }
            "writeBool" => {
                let v = if args[1].s() & 1 == 1 {
                    "true"
                } else {
                    "false"
                };
                self.out(args[0].s(), v);
            }
            "writeByte" => self.out(args[0].s(), &((args[1].s() as u8) as char).to_string()),
            "flushOutput" | "flushBounded" | "publishOutput" | "flushIdle" | "initOutput"
            | "registerExitFlush" | "flushForExit" => {}
            _ => return None,
        }
        Some(super::V::S(0))
    }

    fn out(&mut self, stream: u64, s: &str) {
        match stream {
            1 => self.stdout.push_str(s),
            // 3: `STDERR_NOW`, stderr past the writer.
            2 | 3 => self.stderr.push_str(s),
            _ => panic!("interp: bad stream {stream}"),
        }
    }

    /// Call runtime function `sym`; `Err(code)` means the process exited.
    pub(super) fn rt(&mut self, sym: &str, a: &[u64]) -> Result<u64, i32> {
        match sym {
            "velt_rt_str_concat" => {
                let mut b = self.str_bytes(a[0]);
                b.extend(self.str_bytes(a[1]));
                self.new_str(a[2], &b);
            }
            // Bytes `start..end` of a string (std's line breaking replaces a builder's tail); the
            // piece's unit count (`a[3]`) is the runtime's to keep.
            "velt_rt_str_byte_slice" => {
                let b = self.str_bytes(a[0]);
                let (start, end) = (a[1] as usize, (a[2] as usize).min(b.len()));
                self.new_str(a[4], &b[start.min(end)..end]);
            }
            "velt_test_str_from_f64" => self.new_str(a[1], js_num(f64::from_bits(a[0])).as_bytes()),
            "velt_rt_str_from_bool" => {
                self.new_str(a[1], if a[0] & 1 == 1 { b"true" } else { b"false" })
            }
            "velt_rt_str_clone" | "velt_rt_str_own" => self.str_clone(a[0], a[1]),
            "velt_rt_statics" => {
                // The table's drop function, if its size covers it and it is set.
                let drop = (self.read_u64(a[0]) >= 16).then(|| self.read_u64(a[0] + 8));
                self.statics_drop = drop.filter(|f| *f != 0);
            }
            "velt_rt_str_drop" => {
                if let Some(p) = self.str_heap(a[0]) {
                    self.heap_free(p);
                }
                self.write_bytes(a[0], &[0; 24]);
            }
            "velt_rt_str_cmp" => {
                // Code-unit order, as the runtime's (#377 phase 2b).
                let (x, y) = (self.str_text(a[0]), self.str_text(a[1]));
                return Ok(x.encode_utf16().cmp(y.encode_utf16()) as i32 as u32 as u64);
            }
            // The writers of hand-built programs (builder.rs `stream_writers`).
            "velt_test_write_str" => {
                let s = self.str_text(a[1]);
                self.out(a[0], &s);
            }
            "velt_test_write_i64" => {
                self.out(a[0], &format!("{}{}", a[1] as i64, a[2] as u8 as char))
            }
            "velt_test_write_u64" => self.out(a[0], &format!("{}{}", a[1], a[2] as u8 as char)),
            "velt_test_write_f64" => {
                let n = inspect_num(f64::from_bits(a[1]));
                self.out(a[0], &format!("{n}{}", a[2] as u8 as char))
            }
            "velt_test_write_bool" => self.out(a[0], if a[1] & 1 == 1 { "true" } else { "false" }),
            "velt_test_write_byte" => self.out(a[0], &((a[1] as u8) as char).to_string()),
            "velt_test_panic" => {
                let msg = self.str_text(a[0]);
                self.stderr.push_str(&format!("panic: {msg}\n"));
                return Err(101);
            }
            "velt_rt_exit" => return Err(a[0] as u32 as i32),
            // The CPU's features (std/lang/hooks/cpu.velt): the interpreter runs no gated code, as
            // Cranelift doesn't, so it is on no architecture whose checks run.
            "velt_simd_on_x86" | "velt_simd_on_arm" | "velt_simd_cpu_word" => return Ok(0),
            "velt_simd_cpu_required" | "velt_simd_xgetbv" => return Ok(0),
            "velt_simd_cpu_word_set" => {}
            // The variables the CPU check reads (`VELT_CPU_DISABLE`, `VELT_SIMD_DISABLE`): unset.
            // `VELT_RC_STATS` is `1`: the interpreter counts every block a program leaves, as the
            // debug runtime's block counters do, so std frees what it would keep for the next
            // use (std/lang/hooks/inspect_layout_keep_native.velt).
            "getenv" => {
                if self.c_string(a[0]) != b"VELT_RC_STATS" {
                    return Ok(0);
                }
                let at = self.raw_alloc(2);
                self.write_bytes(at, b"1\0");
                return Ok(at);
            }
            "velt_rt_uncaught_report" => {}
            "velt_rt_set_throw_loc" => self.throw_loc = a[0],
            "velt_rt_throw_loc" => return Ok(self.throw_loc),
            "velt_rt_alloc" => {
                assert!(
                    a[1].is_power_of_two() && a[1] <= 8,
                    "interp: alignment {}",
                    a[1]
                );
                return Ok(self.heap_alloc(a[0]));
            }
            "velt_rt_realloc" => return Ok(self.realloc(a[0], a[1], a[3])),
            // The C library std's clocks call (std/lang/hooks/clock_darwin.velt, clock_linux.velt): its buffer is
            // C memory, kept for the thread's life, so not counted as a leak; the clocks read the
            // emulated time (`exec.now`, ms), the wall clock from 2023-11-14.
            "calloc" => return Ok(self.raw_alloc(a[0] * a[1])),
            "clock_gettime" => {
                let ns = (self.exec.now * 1e6) as u64 + 1;
                let ns = if a[0] == 0 {
                    ns + 1_700_000_000_000_000_000
                } else {
                    ns
                };
                self.write_bytes(a[1], &(ns / 1_000_000_000).to_le_bytes());
                self.write_bytes(a[1] + 8, &(ns % 1_000_000_000).to_le_bytes());
                return Ok(0);
            }
            // Windows' clocks (std/lang/hooks/clock_win32.velt), the same emulated time: the
            // performance counter counts nanoseconds (its frequency is 10^9), and the system
            // time is 100 ns ticks since 1601, 11,644,473,600 s before the Unix epoch.
            "QueryPerformanceFrequency" => {
                self.write_bytes(a[0], &1_000_000_000u64.to_le_bytes());
                return Ok(1);
            }
            "QueryPerformanceCounter" => {
                let ns = (self.exec.now * 1e6) as u64 + 1;
                self.write_bytes(a[0], &ns.to_le_bytes());
                return Ok(1);
            }
            "GetSystemTimePreciseAsFileTime" => {
                let ns = (self.exec.now * 1e6) as u64 + 1 + 1_700_000_000_000_000_000;
                let ticks = ns / 100 + 116_444_736_000_000_000;
                self.write_bytes(a[0], &ticks.to_le_bytes());
                return Ok(0);
            }
            // The test builder's string key hash (`tests/builder.rs` `str_key_hooks`): FNV-1a.
            "velt_test_str_hash" => {
                let b = self.str_bytes(a[0]);
                return Ok(b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &x| {
                    (h ^ x as u64).wrapping_mul(0x100_0000_01b3)
                }));
            }
            "velt_rt_free" => {
                assert_eq!(
                    self.allocs.get(&a[0]).copied(),
                    Some(a[1].max(1)),
                    "interp: free with wrong size"
                );
                self.heap_free(a[0]);
            }
            m if m.starts_with("velt_atomic_") => return Ok(self.atomic(m, a)),
            m if m.starts_with("velt_tls_") => {
                let call = crate::tls::TlsCall::of_symbol(m)
                    .unwrap_or_else(|| panic!("interp: invalid thread-local operation {m}"));
                match call {
                    crate::tls::TlsCall::Get { id, init, .. } => {
                        return Ok(self.tls.get(&id).copied().unwrap_or(init))
                    }
                    crate::tls::TlsCall::Set { id, init, .. } => {
                        let old = self.tls.insert(id, a[0]).unwrap_or(init);
                        self.drops.on_set(id, old, a[0]);
                    }
                }
            }
            // Bit-level helpers std's number printing declares (velt/lang/number).
            "velt_rt_math_f64_bits" | "velt_rt_math_bits_f64" => return Ok(a[0]),
            "velt_rt_math_clz64" => return Ok(a[0].leading_zeros() as u64),
            "velt_rt_math_ctz64" => return Ok(a[0].trailing_zeros() as u64),
            "velt_rt_math_popcount64" => return Ok(a[0].count_ones() as u64),
            "velt_rt_math_umulh" => return Ok(((a[0] as u128 * a[1] as u128) >> 64) as u64),
            // The start-up CPU check's OS queries (std/lang/cpu): the interpreter has no CPU
            // to ask, so every feature reads as absent and programs take the baseline path.
            "sysctlbyname" => return Ok(-1i64 as u64),
            // macOS's detector maps a page for the sysctls' answers: none here (`MAP_FAILED`).
            "mmap" => return Ok(u64::MAX),
            "munmap" => return Ok(0),
            "getauxval" => return Ok(0),
            "IsProcessorFeaturePresent" => return Ok(0),
            m if m.starts_with("velt_rt_math_") => {
                return Ok(math(m, f64::from_bits(a[0])).to_bits())
            }
            other => {
                return self
                    .rt_async(other, a)
                    .unwrap_or_else(|| panic!("interp: unknown extern {other}"))
            }
        }
        Ok(0)
    }

    fn realloc(&mut self, p: u64, old: u64, new: u64) -> u64 {
        // An old size of 0 allocates, as `velt_rt_realloc` does (array growth from empty).
        if old == 0 {
            return self.heap_alloc(new);
        }
        assert_eq!(
            self.allocs.get(&p).copied(),
            Some(old.max(1)),
            "interp: realloc with wrong size"
        );
        let q = self.heap_alloc(new);
        let b = self.read_bytes(p, old.min(new) as usize);
        self.write_bytes(q, &b);
        self.heap_free(p);
        q
    }

    /// Deep copy; static and inline strings are copied bitwise.
    fn str_clone(&mut self, src: u64, dst: u64) {
        if self.str_heap(src).is_none() {
            let b = self.read_bytes(src, 24);
            self.write_bytes(dst, &b);
        } else {
            let b = self.str_bytes(src);
            self.new_str(dst, &b);
        }
    }
}
