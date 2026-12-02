//! A closure only ever called in the function creating it keeps its environment in the frame,
//! whatever it captures (#34): no heap allocation, no copy or transfer glue. One that is passed
//! on or stored still gets a counted heap environment.

mod no_window;
mod test_dir;

/// The VIR of `src`, compiled as `main.velt`.
fn vir_of(src: &str) -> String {
    emitted(src, &[])
}

/// The VIR of `src` as a release build has it.
fn release_vir_of(src: &str) -> String {
    emitted(src, &["--release"])
}

fn emitted(src: &str, args: &[&str]) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .args(args)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The body of the VIR function whose header contains `name`.
fn body<'v>(vir: &'v str, name: &str) -> &'v str {
    function(vir, "internal", name)
}

/// [`body`] of an exported function.
fn exported<'v>(vir: &'v str, name: &str) -> &'v str {
    function(vir, "export", name)
}

fn function<'v>(vir: &'v str, linkage: &str, name: &str) -> &'v str {
    let start = vir
        .find(&format!("{linkage} {name}("))
        .unwrap_or_else(|| panic!("no function {name} in:\n{vir}"));
    let rest = &vir[start..];
    &rest[..rest.find("\n}\n").unwrap_or(rest.len())]
}

#[test]
fn called_closures_get_a_frame_env() {
    let vir = vir_of(
        "function main() {
           const k: number = 3;
           const scale = (x: number): number => x * k;
           let t: number = 0;
           for (let i: number = 0; i < 4; i++) {
             t += scale(i);
           }
           const s = `x${t}`;
           const len = (): number => s.length;
           const xs: string[] = [s];
           const grow = () => { xs.push(s); };
           for (const x of xs) {
             if (xs.length < 3) { grow(); }
           }
           console.log(t, len(), ((y: number): number => y * k)(2), xs.length);
         }",
    );
    assert!(!vir.contains("_Genv_clone_"), "{vir}");
    // `len` borrows `s` (#444). `grow`, called inside a loop over the array it changes, owns
    // what it captures; that is dropped with it.
    assert!(vir.contains("_Genv_drop_frame_"), "{vir}");
}

#[test]
fn stored_closures_keep_a_heap_env() {
    let vir = vir_of(
        "function main() {
           const k: number = 3;
           const scale = (x: number): number => x * k;
           const fs = [scale];
           console.log(fs[0](2));
         }",
    );
    assert!(body(&vir, "_V4main").contains("velt_rt_alloc"), "{vir}");
}

#[test]
fn borrowing_held_closures_get_a_frame_env() {
    // `step` and `line` borrow `this` and `me` (#444) and are only called (#34).
    let vir = vir_of(
        "class T {
           n: number = 0;
           bump(k: number): number {
             const step = () => { this.n += k; };
             step();
             const me = this;
             const line = (): number => me.n * 2;
             return line();
           }
         }
         function main() { const t = new T(); console.log(t.bump(2)); }",
    );
    assert!(!body(&vir, "_V1TM4bump").contains("velt_rt_alloc"), "{vir}");
    assert!(!vir.contains("_Genv_clone_"), "{vir}");
    assert!(!vir.contains("_Genv_drop_"), "{vir}");
}

/// The program of `bench/closures_held.velt` with `then` after the string closure is made.
fn held_in_loop(then: &str) -> String {
    format!(
        "function main() {{
           const words = [\"alpha\", \"beta\", \"gamma\", \"delta\"];
           let total = 0;
           for (let i = 0; i < 3000; i++) {{
             const k = i % 7 + 1;
             const m = i % 3;
             const scale = (x: i64) => x * k + m;
             const w = words[i % 4];
             const score = (n: i64) => n + (w.length as i64) * k;
             {then}
             total = (total + scale(i) + scale(i + 1) + score(i)) % 1000000007;
           }}
           console.log(total);
         }}"
    )
}

#[test]
fn held_closures_leave_no_call_and_no_string_copy_in_a_release_loop() {
    // Their calls are inlined, their environments' drop entries known to be null, and the
    // string is borrowed from the array (#4176).
    let vir = release_vir_of(&held_in_loop(""));
    let main = exported(&vir, "velt_main");
    assert!(!main.contains("velt_rt_str_clone"), "{main}");
    assert!(!main.contains(": fn(ptr"), "{main}");
    assert!(!main.contains("closure"), "{main}");
}

#[test]
fn a_held_closures_string_is_copied_when_its_array_changes() {
    let vir = release_vir_of(&held_in_loop("words[i % 4] = `${i}`;"));
    let main = exported(&vir, "velt_main");
    assert!(main.contains("velt_rt_str_clone"), "{main}");
    assert!(!main.contains(": fn(ptr"), "{main}");
}
