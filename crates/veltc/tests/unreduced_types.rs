//! A type-level form that can't be evaluated is an error where code of the program has it (#943,
//! velt_vir `Cx::unreduced`), and none where only a look at the whole program meets it: which pass
//! of lowering looks first depends on what else the program is built with, so an error from there
//! came with the prebuilt objects of std's hooks and not without.

mod no_window;
mod test_dir;

const PROGRAM: &str = "\
interface Arms<T, R> { pending?: () => R; ready: (value: T) => R; }
interface State<T> { match<R>(arms: Arms<T, R>): R | undefined; }
function provide(value: unknown): any {
  return { get state() {}, get value() {}, match(arms: any): any { return arms.ready(value); } };
}
function use<T>(v: T): State<T> { return provide(v) as State<T>; }
const s = use({ id: 7 });
try { s.match({ ready: () => { throw new Error(\"arm\"); } }); } catch (e) {}
interface Two { list<A>(a: A): A[]; }
const two = { list: (a: any): any => [a, a] } as any as Two;
console.log(two.list(4).length);
";

#[test]
fn a_program_builds_with_the_prebuilt_hooks_as_without() {
    let dir = test_dir::TestDir::new();
    let file = dir.path().join("main.velt");
    std::fs::write(&file, PROGRAM).unwrap();
    // The first build fills the cache with the objects that the later ones take.
    for build in 1..=3 {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .arg("run")
            .arg(&file)
            .env("VELT_HOME", dir.path().join("home"))
            .env("VELT_BUILD_CACHE", dir.path().join("cache"))
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_PREBUILT_HOOKS", "fill")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "build {build}: {err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "2\n", "build {build}");
    }
}
