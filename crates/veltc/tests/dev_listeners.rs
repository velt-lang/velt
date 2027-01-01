//! Listeners under `velt dev`, whose supervisor keeps them across restarts (`veltc::dev::handover`,
//! std/net/fd_handed.velt): each one a program has open is a socket of its own, as in `velt run`, and gets
//! that socket again when it is closed and opened again, after a hot swap and after a restart.

use std::io::Read;
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

mod no_window;
// Its HTTP and signal helpers serve tests/reload.rs.
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::{Dev, Mark};
use test_dir::TestDir;

/// What the connection to `port` says before it ends.
fn said(port: &str) -> String {
    let mut c = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
    // A hang guard.
    c.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let mut s = String::new();
    c.read_to_string(&mut s).unwrap();
    s
}

fn start(dir: &Path, program: &str, env: &[(&str, &str)]) -> Dev {
    std::fs::write(dir.join("main.velt"), program).unwrap();
    Dev::start_with_env(dir, &[], env)
}

/// The end of the line of stdout after `mark` that starts with `name `.
fn after(dev: &Dev, mark: Mark, name: &str) -> String {
    let line = dev.stdout_line(mark, &format!("{name} "));
    let line = line.unwrap_or_else(|e| panic!("{e}"));
    line.rsplit(' ').next().unwrap().to_string()
}

const SEVERAL: &str = r#"import { listen, ListenOptions, TcpListener } from "velt/net";

// What listening on `addr` comes to.
async function outcome(addr: string, opts?: ListenOptions): Promise<string> {
  try {
    const l = await listen(addr, opts);
    l.close();
    return "listens";
  } catch (e: any) {
    return e.code;
  }
}

// A listener on a port nobody has.
async function onFree(opts?: ListenOptions): Promise<TcpListener> {
  for (let port = 23817; ; port += 13) {
    try {
      return await listen(`127.0.0.1:${port}`, opts);
    } catch (e) {
      continue;
    }
  }
}

async function main() {
  const a = await listen("127.0.0.1:0");
  const b = await listen("127.0.0.1:0");
  const [c, d] = await Promise.all([listen("127.0.0.1:0"), listen("127.0.0.1:0")]);
  const ports = [a.port, b.port, c.port, d.port];
  console.log("different:", new Set(ports).size);
  a.close();
  c.close();
  const a2 = await listen("127.0.0.1:0");
  const c2 = await listen("127.0.0.1:0");
  console.log("their own again:", a2.port == ports[0], c2.port == ports[2]);

  console.log("another's port:", await outcome(`127.0.0.1:${b.port}`));
  const fixed = await onFree();
  const addr = `127.0.0.1:${fixed.port}`;
  console.log("a fixed port twice:", await outcome(addr), await outcome(addr, { reusePort: true }));
  fixed.close();
  console.log("closed before:", await outcome(addr));
  const shared = await onFree({ reusePort: true });
  const same = `127.0.0.1:${shared.port}`;
  console.log(
    "shared:",
    await outcome(same, { reusePort: true }),
    await outcome(same),
    await outcome(same, { reusePort: true, exclusive: true }),
  );
  shared.close();
  const first = await listen(same, { reusePort: true, exclusive: true });
  console.log("shared with an exclusive one:", await outcome(same, { reusePort: true }));
  first.close();
  process.exit(0);
}
"#;

#[test]
fn each_open_listener_is_a_socket_of_its_own() {
    let dir = TestDir::new();
    let dev = start(dir.path(), SEVERAL, &[]);
    dev.wait_stderr(Mark::default(), "program exited with code 0")
        .unwrap_or_else(|e| panic!("{e}"));
    let out = dev.stdout_since(Mark::default());
    // (Listeners can't share a port on Windows.)
    let shared = if cfg!(windows) {
        "shared: EADDRINUSE EADDRINUSE EADDRINUSE"
    } else {
        "shared: listens EADDRINUSE EADDRINUSE"
    };
    let joined = if cfg!(windows) {
        "shared with an exclusive one: EADDRINUSE"
    } else {
        "shared with an exclusive one: listens"
    };
    let want = [
        "different: 4",
        "their own again: true true",
        "another's port: EADDRINUSE",
        "a fixed port twice: EADDRINUSE EADDRINUSE",
        "closed before: listens",
        shared,
        joined,
    ];
    assert_eq!(out, want, "{}", dev.transcript());
}

/// Two servers; each connection to the first has the function `more` open another listener, which stays.
const SERVERS: &str = r#"import { listen, TcpListener } from "velt/net";

const kept: TcpListener[] = [];

async function more(): Promise<string> {
  const l = await listen("127.0.0.1:0");
  kept.push(l);
  return `first ${l.port}`;
}

async function serve(l: TcpListener, answer: () => Promise<string>) {
  while (true) {
    const c = await l.accept();
    await c.write(await answer());
    c.shutdown();
    c.close();
  }
}

async function main() {
  const one = await listen("127.0.0.1:0");
  const two = await listen("127.0.0.1:0");
  spawn(serve(one, more));
  spawn(serve(two, async () => "the other"));
  console.log("one", one.port);
  console.log("two", two.port);
  await sleep(1000000000);
}
"#;

fn ports(dev: &Dev, mark: Mark) -> [String; 2] {
    ["one", "two"].map(|name| after(dev, mark, name))
}

#[test]
fn a_hot_swap_opens_listeners_beside_the_open_ones() {
    let dir = TestDir::new();
    let dev = start(dir.path(), SERVERS, &[]);
    let [one, two] = ports(&dev, Mark::default());
    assert_eq!(said(&two), "the other");
    let first = said(&one);
    let mark = dev.mark();
    let changed = SERVERS.replace("`first ${", "`changed ${");
    std::fs::write(dir.path().join("main.velt"), changed).unwrap();
    dev.wait_outcome(mark);
    let next = said(&one);
    let port = |s: &str| s.rsplit(' ').next().unwrap().to_string();
    assert!(next.starts_with("changed "), "{next}\n{}", dev.transcript());
    let all = [one, two, port(&first), port(&next)];
    let different: std::collections::HashSet<_> = all.iter().collect();
    assert_eq!(different.len(), 4, "{all:?}\n{}", dev.transcript());
}

/// A program started again (here after it crashed) gets the sockets by the order it opens its listeners in:
/// each its own where that is as before, the other's where an edit changed it.
#[test]
fn a_restart_gives_the_sockets_in_the_order_they_are_asked_for() {
    let dir = TestDir::new();
    let dev = start(dir.path(), SERVERS, &[("VELT_DEV_CRASH_ON_RELOAD", "1")]);
    let [one, two] = ports(&dev, Mark::default());
    let mark = dev.mark();
    let changed = SERVERS.replace("\"the other\"", "\"still the other\"");
    std::fs::write(dir.path().join("main.velt"), &changed).unwrap();
    assert_eq!(ports(&dev, mark), [one.clone(), two.clone()]);
    assert_eq!(said(&two), "still the other");

    let mark = dev.mark();
    let (a, b) = ("  const one = ", "  const two = ");
    let listen = "await listen(\"127.0.0.1:0\");\n";
    let swapped = changed.replace(
        &format!("{a}{listen}{b}{listen}"),
        &format!("{b}{listen}{a}{listen}"),
    );
    assert_ne!(swapped, changed);
    std::fs::write(dir.path().join("main.velt"), swapped).unwrap();
    assert_eq!(ports(&dev, mark), [two, one.clone()]);
    assert_eq!(said(&one), "still the other");
}
