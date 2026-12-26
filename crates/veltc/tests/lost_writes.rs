//! A value an object can't hold, written through a wider type it is seen at (#6861): the program
//! stops where it could see that the object lacks the write, and goes on where only another
//! object is looked at, or this one before the write.

mod no_window;
mod test_dir;

/// What most of the programs begin with.
const BEGIN: &str = r#"type Row = { name: string | null };
class P { name = "p"; k = 1; }
function clear(row: Row): void { row.name = null; }
"#;

/// Runs each program: its exit code, what it printed and what it said.
fn run(programs: &[&str]) -> Vec<(i32, String, String)> {
    let dir = test_dir::TestDir::new();
    let one = |(i, src): (usize, &&str)| {
        let file = dir.path().join(format!("p{i}.velt"));
        let begin = if src.contains("type ") { "" } else { BEGIN };
        std::fs::write(&file, format!("{begin}{src}\n")).unwrap();
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .arg("run")
            .arg(&file)
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
        (
            out.status.code().unwrap_or(-1),
            text(&out.stdout),
            text(&out.stderr),
        )
    };
    programs.iter().enumerate().map(one).collect()
}

/// As in Node.
#[test]
fn another_object_or_an_earlier_look_stops_nothing() {
    let programs = [
        (
            r#"type Small = { a: { n: number } };
class In { n = 1; k = 2; }
class Out { a = new In(); z = 1; }
function write(s: Small): number { s.a = { n: 5 }; return s.a.n; }
function given(x: any): number { return write(x); }
const keep = new Out();
const z = (keep as any) as { z: number };
z.z = 4;
console.log(given(new Out()), keep.a.n, keep.z);"#,
            "5 1 4\n",
        ),
        (
            r#"type Row = { name: string | null };
function clear(row: Row): boolean { row.name = null; return row.name === null; }
const kept = { name: "a" };
const other = { name: "c" };
console.log(clear(other as any), kept.name);"#,
            "true a\n",
        ),
        (
            r#"type Row = { name: string | null };
class P { name = "p"; k = 1; }
function clear(row: Row): boolean { row.name = null; return row.name === null; }
const kept = new P();
console.log(clear(new P() as any), kept.name);"#,
            "true p\n",
        ),
        (
            r#"type Row = { name: string | null };
function clear(row: Row): boolean { row.name = null; return row.name === null; }
const kept = { name: "a" };
const other = { name: "c" };
const c = clear(other as any);
console.log(c, JSON.stringify(kept));
console.log(kept);"#,
            "true {\"name\":\"a\"}\n{ name: 'a' }\n",
        ),
        (
            r#"type Row = { name: string | null };
function clear(row: Row): boolean { row.name = null; return row.name === null; }
const other = { name: "c" };
const copy = { ...other };
function show(p: { name: string }): string { return p.name + "!"; }
const s = show(other);
console.log(s, copy.name, clear(other as any));"#,
            "c! c true\n",
        ),
        (
            r#"type Opt = { n: number; name: string | null };
const rows = [{ n: 1, name: "a" }, { n: 2, name: "b" }];
let cleared = 0;
for (const x of rows) {
  const o = (x as any) as Opt;
  if (x.name.length > 0 && o.n > 1) {
    o.name = null;
    cleared += o.name === null ? 1 : 0;
  }
}
console.log(cleared);"#,
            "1\n",
        ),
        (
            r#"const o: any = { v: 1 };
const i: { v: any } = o;
i.v = "s";
console.log(o.v);"#,
            "s\n",
        ),
        (
            r#"const o: any = { v: 1, w: 2 };
const i: { v: unknown } = o;
i.v = "s";
console.log(o.v, JSON.stringify(o));"#,
            "s {\"v\":\"s\",\"w\":2}\n",
        ),
        (
            r#"const all = [new P(), new P()]; let n = 0; for (const p of all) { if (p.name === "p") { clear(p as any); n++; } } console.log(n);"#,
            "2\n",
        ),
        (
            r#"function name(p: P): string { return p.name; }
const p = new P(); console.log(name(p)); clear(p as any); console.log("done");"#,
            "p\ndone\n",
        ),
        (
            r#"function go(): number { const a = new P(), b = new P(); clear(a as any); return b.name.length; } console.log(go(), go());"#,
            "1 1\n",
        ),
    ];
    let ran = run(&programs.map(|p| p.0));
    for ((src, want), (code, out, err)) in programs.iter().zip(ran) {
        assert_eq!((code, out.as_str()), (0, *want), "{src}\n{err}");
    }
}

/// The write would be lost without a word: in each, the object read is the one written.
#[test]
fn the_object_written_still_stops_the_program() {
    let programs = [
        r#"const p = new P();
try { clear(p as any); console.log("lost"); } catch (e) { console.log("stopped"); }
console.log(p.name);"#,
        r#"const all = [new P(), new P()];
try { for (const p of all) clear(p as any); console.log("lost"); } catch (e) { console.log("stopped"); }
console.log(all[0].name);"#,
        r#"type Row = { name: string | null };
class P { name = "p"; k = 1; }
function pick(a: P, b: P, first: boolean): P { return first ? a : b; }
function clear(row: Row): void { row.name = null; }
const a = new P(), b = new P();
const c = pick(a, b, true);
try { clear(c as any); console.log("lost"); } catch (e) { console.log("stopped"); }
console.log(a.name);"#,
        r#"type Row = { name: string | null };
class P { name = "p"; k = 1; wipe(): void { const r = (this as any) as Row; r.name = null; } }
const a = new P();
try { a.wipe(); console.log("lost"); } catch (e) { console.log("stopped"); }
console.log(a.name);"#,
        r#"type Row = { name: string | null };
class P { name = "p"; k = 1; constructor() { const r = (this as any) as Row; r.name = null; } }
let a: P | null = null;
try { a = new P(); console.log("lost"); } catch (e) { console.log("stopped"); }
console.log(a === null ? "none" : a.name);"#,
        r#"const p = new P(); clear(p as any); console.log(JSON.stringify(p));"#,
        r#"const p = new P(); clear(p as any); console.log(p);"#,
        r#"const box = { p: new P() }; clear(box.p as any); console.log(box.p.name);"#,
        r#"let p = new P(); const q = p; p = new P(); clear(q as any); console.log(p.name); clear(p as any); console.log(p.name);"#,
        r#"function name(p: P): string { return p.name; }
const p = new P(); console.log(name(p)); clear(p as any); console.log(name(p));"#,
        r#"const get = (): P => new P(); const p = get(); clear(p as any); console.log(p.name);"#,
        r#"const m = new Map<string, P>(); m.set("a", new P()); clear(m.get("a") as any); console.log(m.get("a")!.name);"#,
        r#"const p = new P(); const f = () => p.name; clear(p as any); console.log(f());"#,
        r#"async function go(p: P): Promise<string> { await null; clear(p as any); return p.name; } console.log(await go(new P()));"#,
        r#"const all = [new P(), new P()]; for (const p of all) { if (p.name === "p") clear(p as any); } console.log(all.map((p) => p.name).join());"#,
    ];
    for (src, (code, _, err)) in programs.iter().zip(run(&programs)) {
        let stopped = err.contains("TypeError: the value is not a string (it is null)");
        assert!(code != 0 && stopped, "{src}\n{code}: {err}");
    }
}
