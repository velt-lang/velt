"""Insert exclusive counters in an isolated source export, for Linux measurements."""
from pathlib import Path

def change(name, old, new):
    p = Path("crates") / name
    s = p.read_text()
    assert s.count(old) == 1, (name, old)
    p.write_text(s.replace(old, new))

def enter(name, sig, slot):
    s = (Path("crates") / name).read_text()
    i = s.index(sig)
    old = s[i:s.index("{",i)+1]
    change(name, old, old + f"\n    let _timer = vpm::probe::measure({slot});")

probe = Path("crates/vpm/src/probe.rs")
with probe.open("a") as f:
    f.write(r"""
thread_local! {
    static TOTALS: std::cell::Cell<([[u64; 8]; 3],[u64; 8])> =
        const { std::cell::Cell::new(([[0; 8]; 3], [0; 8])) };
    static FD: std::cell::RefCell<Option<std::fs::File>> = const { std::cell::RefCell::new(None) };
}
unsafe extern "C" {
    fn clock_gettime(id:i32, t:*mut [i64;2]) -> i32;
    fn syscall(n:i64, ...) -> i64;
}

fn start_counter() {
    use std::os::fd::FromRawFd;
    // Linux x86-64 perf_event_attr, hardware instructions of this thread in user mode.
    let mut attr = [0u64;16];
    attr[0] = 128u64 << 32;
    attr[1] = 1;
    attr[4] = 3;
    attr[5] = (1<<5)|(1<<6);
    let fd = unsafe { syscall(298, attr.as_ptr(), 0i64,-1i64,-1i64,0i64) };
    assert!(fd >= 0, "counter: {}", std::io::Error::last_os_error());
    FD.with(|f| f.replace(Some(unsafe { std::fs::File::from_raw_fd(fd as i32) })));
}

fn now() -> [u64;3] {
    use std::io::Read;
    let mut t = [0i64;2];
    let mut b = [0;24];
    FD.with(|f| f.borrow_mut().as_mut().unwrap().read_exact(&mut b).unwrap());
    assert_eq!(b[8..16], b[16..24], "counter not running throughout");
    assert_eq!(unsafe { clock_gettime(3,&mut t) },0);
    let cpu = t[0] as u64 * 1_000_000_000 + t[1] as u64;
    assert_eq!(unsafe { clock_gettime(1,&mut t) },0);
    let wall = t[0] as u64 * 1_000_000_000 + t[1] as u64;
    [wall,cpu,u64::from_ne_bytes(b[0..8].try_into().unwrap())]
}

pub struct Timer(usize, [u64;3], [u64;3]);
pub fn measure(slot: usize) -> Option<Timer> {
    if slot == 0 {
        start_counter();
        TOTALS.set(([[0; 8];3], [0; 8]));
    } else if FD.with(|f| f.borrow().is_none()) { return None; }
    Some(Timer(slot, now(), TOTALS.get().0.map(|x| x.iter().sum())))
}
impl Drop for Timer {
    fn drop(&mut self) {
        let end = now();
        let (mut times, mut counts) = TOTALS.get();
        for n in 0..3 {
            let inner = times[n].iter().sum::<u64>() - self.2[n];
            times[n][self.0] += end[n] - self.1[n] - inner;
        }
        counts[self.0] += 1;
        TOTALS.set((times, counts));
        if self.0 == 0 {
            FD.with(|f| f.take());
            eprintln!("load-stats [{times:?},{counts:?}]");
        }
    }
}
""")
for sig, slot in [("pub fn read_to_string(path: &Path) -> std::io::Result<String> {", 1),
                  ("pub fn content_hash(bytes: &[u8]) -> String {", 2)]:
    change("vpm/src/probe.rs", sig, sig + f"\n    let _timer = measure({slot});")
change("veltc/src/driver.rs","let loaded = all_std::load(sess, opts, scope)?;",
       "let timer = vpm::probe::measure(0); let loaded = all_std::load(sess, opts, scope)?; drop(timer);")
loader = "velt_loader/src/lib.rs"
line = "let parsed = velt_syntax::parse_with(file, self.sm.get(file).text(), &opts);"
change(loader, line, "let timer = vpm::probe::measure(3); "+line+" drop(timer);")
enter(loader, "fn resolve_imports(", 4)
enter(loader, "fn add(\n", 6)
enter(loader, "fn load_globals(", 7)
for sig in ("pub(crate) fn open_for(", "pub(crate) fn read(&self, path: &Path) -> Option<String>", "pub(crate) fn read_unparsed(", "pub(crate) fn parse_std(", "pub(crate) fn parse_std_unplaced("):
    enter("velt_loader/src/std_snapshot.rs",sig,5)
