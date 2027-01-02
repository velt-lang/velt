//! `velt dev --js`: the folder a program finds its page's script in, after each kind of save. The page is
//! read by its texts. And a module that is missing, in a page and in a program. Nothing here waits for a time, only for what `velt dev` says or writes.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::Dev;
use test_dir::TestDir;

const LIMIT: Duration = Duration::from_secs(120);

/// A program that says what it is told, and answers what a test asks it by the file `ask`: a number that
/// makes the question another, then what is given to `scriptChange` or `script`.
const PROGRAM: &str = r#"
import { onScript, script, scriptChange, type ScriptChange } from "velt/dev";
import { existsSync, readFileSync } from "velt/fs";

const WOKEN = new Atomic<u32>(0);
function said(c: ScriptChange | null): string {
  if (c == null) {
    return "null";
  }
  return [c.reload ? "reload" : "keep", c.error == null ? "well" : "wrong", c.number, ...c.modules].join(" ");
}
console.log("first " + said(scriptChange()));
const off = onScript(() => {
  WOKEN.add(100);
});
off();
onScript(() => {
  WOKEN.add(1);
});
let woken: u32 = 0;
let asked = "";
setInterval(() => {
  if (WOKEN.load() !== woken) {
    woken = WOKEN.load();
    console.log("woken " + (woken < 100 ? said(scriptChange()) : "after off"));
  }
  const ask = existsSync("ask") ? readFileSync("ask") : "";
  if (ask.endsWith("\n") && ask !== asked) {
    asked = ask;
    const [n, what] = ask.trim().split(" ");
    const m = what.startsWith("/") ? script(what) : null;
    const answer = what.startsWith("/")
      ? (m == null ? "null" : JSON.stringify([m.text, m.map]))
      : said(scriptChange(Number(what)));
    console.log("answer" + n + " " + answer);
  }
}, 5);
console.log("script " + (process.env.VELT_DEV_SCRIPT ?? "none"));
"#;

struct Page {
    // (Before its folder, as `velt dev` still writes there until it ends.)
    dev: Dev,
    dir: TestDir,
    script: PathBuf,
    asked: Cell<u32>,
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Whole at once: one that is read while it is written is an error or a change of its own.
    let whole = dir.join("being saved");
    std::fs::write(&whole, text).unwrap();
    std::fs::rename(whole, path).unwrap();
}

impl Page {
    fn start(mode: &[&str]) -> Page {
        Page::start_in(TestDir::new(), mode)
    }

    fn start_in(dir: TestDir, mode: &[&str]) -> Page {
        for (file, text) in [
            (
                "package.velt",
                "import type { Package } from \"velt/package\";
export const pkg: Package = { name: \"app\", version: \"0.1.0\" };
",
            ),
            (
                "page/main.ts",
                "import { hello } from \"../src/hello\";
import { own } from \"./own\";
declare const document: any;
document.title = hello(own);
",
            ),
            ("page/own.ts", "export const own: string = \"own\";\n"),
            (
                "src/hello.ts",
                "import { mark } from \"./mark\";
export function hello(s: string): string { return s + mark(); }
",
            ),
            (
                "src/mark.ts",
                "export function mark(): string { return \"!\"; }\n",
            ),
            ("main.velt", PROGRAM),
        ] {
            if !dir.path().join(file).exists() {
                write(dir.path(), file, text);
            }
        }
        let mut args = mode.to_vec();
        args.extend(["--js", "page/main.ts"]);
        let dev = Dev::start(dir.path(), &args);
        let script = dev.stdout_after("script ").unwrap();
        Page {
            dir,
            dev,
            script: script.trim().into(),
            asked: Cell::new(0),
        }
    }

    /// What the program answers: to a number `scriptChange` of it, to an address `script` of it.
    fn ask(&self, what: impl std::fmt::Display) -> String {
        let n = self.asked.get() + 1;
        self.asked.set(n);
        self.save("ask", &format!("{n} {what}\n"));
        let answer = self.dev.stdout_after(&format!("answer{n} ")).unwrap();
        answer.trim().to_string()
    }

    /// Saves `text` as `file`; the list once it has one more change than `before`.
    #[track_caller]
    fn change(&self, file: &str, text: &str) -> Value {
        let before = self.list()["number"].as_u64();
        self.save(file, text);
        self.once(|l| l["number"].as_u64() > before)
    }

    /// [`Self::change`] of a file that is right: the list with that change. (A file read while it is
    /// written may be an error first, which has a number too, and no change.)
    #[track_caller]
    fn change_well(&self, file: &str, text: &str) -> Value {
        let before = self.list()["number"].as_u64();
        self.save(file, text);
        self.once(|l| l["number"].as_u64() > before && l["error"].is_null())
    }

    fn list(&self) -> Value {
        let list = std::fs::read(self.script.join("js.json")).unwrap();
        serde_json::from_slice(&list).unwrap()
    }

    /// The list once `is` holds of it.
    #[track_caller]
    fn once(&self, is: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let list = self.list();
            if is(&list) {
                return list;
            }
            let said = || format!("{list:#}\n{}", self.dev.transcript());
            assert!(start.elapsed() < LIMIT, "{}", said());
            std::thread::yield_now();
        }
    }

    fn save(&self, file: &str, text: &str) {
        write(self.dir.path(), file, text);
    }

    fn text(&self, list: &Value, address: &str) -> String {
        let name = list["files"][address].as_str().expect(address);
        assert!(self.script.join(format!("{name}.map")).is_file());
        std::fs::read_to_string(self.script.join(name)).unwrap()
    }
}

fn changes(list: &Value) -> usize {
    list["changes"].as_array().unwrap().len()
}

fn a_page_is_followed(mode: &[&str]) {
    let page = Page::start(mode);
    let first = page.list();
    assert_eq!((&first["number"], changes(&first)), (&first["from"], 0));
    assert_eq!(first["entry"], "/page/main.ts");
    let main = page.text(&first, "/page/main.ts");
    assert!(
        main.starts_with(
            "import { hello } from \"/src/hello.ts\";\nimport { own } from \"/page/own.ts\";\n"
        ),
        "{main}"
    );

    // What changed and what imports it, by the newest address; the rest keeps its own.
    page.save(
        "src/mark.ts",
        "export function mark(): string { return \"?\"; }\n",
    );
    let list = page.once(|l| changes(l) == 1);
    let n = list["changes"][0][0].as_u64().unwrap();
    let at = |file: &str| format!("/{file}?v={n}");
    let modules = [at("src/mark.ts"), at("src/hello.ts"), at("page/main.ts")];
    assert_eq!(list["changes"][0][1], serde_json::json!(modules));
    assert_eq!(list["entry"], modules[2]);
    assert!(page.text(&list, &modules[0]).contains("\"?\""));
    let main = page.text(&list, &modules[2]);
    assert!(main.contains(&format!("\"{}\"", modules[1])) && main.contains("\"/page/own.ts\""));
    // The first address goes on giving the page as it is.
    let newest = page.text(&list, "/page/main.ts");
    assert_eq!(newest, format!("export * from \"{}\";\n", modules[2]));
    // A browser may still be asking for the ones before.
    assert!(page.text(&list, "/src/mark.ts").contains("\"!\""));
}

#[test]
fn a_page_is_followed_in_the_jit() {
    a_page_is_followed(&[]);
}

#[test]
fn a_page_is_followed_with_executables() {
    a_page_is_followed(&["--exe"]);
}

#[test]
fn a_mistake_keeps_the_script_and_is_told() {
    let page = Page::start(&[]);
    page.save("page/own.ts", "export const own: string = ;\n");
    let list = page.once(|l| l["error"].is_string());
    assert!(
        list["error"]
            .as_str()
            .unwrap()
            .contains("own.ts:1:28: error"),
        "{list}"
    );
    assert_eq!(
        (changes(&list), &list["entry"]),
        (0, &"/page/main.ts".into())
    );
    page.save("page/own.ts", "export const own: string = \"mended\";\n");
    let list = page.once(|l| changes(l) == 1);
    assert_eq!(list["error"], Value::Null);
    // The same text again is no change, and a file that isn't there yet is waited for.
    page.save("page/own.ts", "export { own } from \"./new\";\n");
    page.once(|l| l["error"].is_string());
    page.save("page/new.ts", "export const own: string = \"new\";\n");
    let list = page.once(|l| changes(l) == 2);
    let modules = list["changes"][1][1].as_array().unwrap();
    let paths: Vec<&str> = modules
        .iter()
        .map(|m| m.as_str().unwrap().split('?').next().unwrap())
        .collect();
    assert_eq!(paths, ["/page/new.ts", "/page/own.ts", "/page/main.ts"]);
}

/// A save that empties the file, or begins it, and fills it after: what is there in between may be told as
/// a mistake, and is none any more once the whole text is there.
#[test]
fn a_file_read_while_it_is_saved_is_right_in_the_end() {
    let page = Page::start(&[]);
    let own = page.dir.path().join("page/own.ts");
    let whole = "export const own: string = \"whole\";\n";
    // In the file itself, as `save` would put it there in one piece.
    std::fs::write(&own, &whole[..26]).unwrap();
    page.once(|l| l["error"].is_string());
    std::fs::write(&own, whole).unwrap();
    let list = page.once(|l| l["error"].is_null());
    let n = list["number"].as_u64().unwrap();
    assert!(page
        .text(&list, &format!("/page/own.ts?v={n}"))
        .contains("whole"));
    assert_eq!(
        page.ask(n - 1),
        format!("keep well {n} /page/own.ts?v={n} /page/main.ts?v={n}")
    );
}

/// The new text is there at once; what the check says of a file the program has too comes after it.
#[test]
fn a_wrong_type_in_a_shared_file_is_told_after() {
    let page = Page::start(&[]);
    page.save(
        "src/mark.ts",
        "export function mark(): string { return 1; }\n",
    );
    let list = page.once(|l| changes(l) == 1);
    let address = list["changes"][0][1][0].as_str().unwrap();
    assert!(page.text(&list, address).contains("return 1;"));
    let list = page.once(|l| l["error"].is_string());
    assert!(
        list["error"].as_str().unwrap().contains("mismatched types"),
        "{list}"
    );
    assert_eq!(changes(&list), 1);
}

#[test]
fn without_the_flag_there_is_none() {
    let dir = TestDir::new();
    let text = "console.log(\"script \" + (process.env.VELT_DEV_SCRIPT ?? \"none\"));\n";
    write(dir.path(), "main.velt", text);
    let dev = Dev::start(dir.path(), &[]);
    assert_eq!(dev.stdout_after("script ").unwrap().trim(), "none");
}

const MARK: &str = "export function mark(): string { return \"?\"; }\n";

fn a_program_is_told(mode: &[&str]) {
    let page = Page::start(mode);
    let n = page.list()["number"].as_u64().unwrap();
    let first = page.dev.stdout_after("first ").unwrap();
    assert_eq!(first.trim(), format!("keep well {n}"));
    assert_eq!(page.ask(n), "null");

    let list = page.change("page/own.ts", "export const own: string = \"2\";\n");
    let n1 = list["number"].as_u64().unwrap();
    let told = format!("keep well {n1} /page/own.ts?v={n1} /page/main.ts?v={n1}");
    assert_eq!(page.dev.stdout_after("woken ").unwrap().trim(), told);
    let answer: Value = serde_json::from_str(&page.ask(format!("/page/own.ts?v={n1}"))).unwrap();
    assert!(answer[0].as_str().unwrap().contains("\"2\""));
    assert!(answer[1].as_str().unwrap().contains("own.ts"));
    // Only what is in the list is given.
    assert_eq!(page.ask("/page/own.ts?v=1"), "null");
    assert_eq!(page.ask("/../package.velt"), "null");

    // One that reads after two saves is given both, each module once.
    let n2 = page.change("src/mark.ts", MARK)["number"].as_u64().unwrap();
    let both = [
        format!("/page/own.ts?v={n1}"),
        format!("/src/mark.ts?v={n2}"),
        format!("/src/hello.ts?v={n2}"),
        format!("/page/main.ts?v={n2}"),
    ];
    assert_eq!(page.ask(n), format!("keep well {n2} {}", both.join(" ")));
    assert_eq!(
        page.ask(n1),
        format!("keep well {n2} {}", both[1..].join(" "))
    );

    // A mistake is told while it is there. The check of the save before may still run and meet it first: it
    // says the first half of it, with a number of its own, and the page's own reading says it all.
    page.save("page/own.ts", "export const own: string = ;\n");
    let whole = |error: &str| error.contains("has no `own`");
    let list = page.once(|l| l["error"].as_str().is_some_and(whole));
    let n3 = list["number"].as_u64().unwrap();
    assert_eq!(page.ask(n2), format!("keep wrong {n3}"));
    let list = page.change("page/own.ts", "export const own: string = \"2\";\n");
    let n4 = list["number"].as_u64().unwrap();
    let said = || format!("{list:#}\n{}", page.dev.transcript());
    assert_eq!(page.ask(n2), format!("keep well {n4}"), "{}", said());

    // A number of nobody's, as of a `velt dev` before this one, or one after it.
    for number in [0, 1, n - 1, n4 + 1] {
        assert_eq!(page.ask(number), format!("reload well {n4}"));
    }
}

#[test]
fn a_program_is_told_in_the_jit() {
    a_program_is_told(&[]);
}

#[test]
fn a_program_is_told_with_executables() {
    a_program_is_told(&["--exe"]);
}

#[test]
fn numbers_go_on_in_the_next_velt_dev() {
    let page = Page::start(&[]);
    let old = page.change("src/mark.ts", MARK)["number"].as_u64().unwrap();
    let Page { dir, dev, .. } = page;
    drop(dev);
    let page = Page::start_in(dir, &[]);
    let n = page.list()["number"].as_u64().unwrap();
    assert!(n > old);
    assert_eq!(page.ask(old), format!("reload well {n}"));
}

/// A page from before the changes that are kept is loaded again, and the texts only it had go.
#[test]
fn old_changes_are_forgotten() {
    let page = Page::start(&[]);
    let first = page.list()["number"].as_u64().unwrap();
    let mut numbers = vec![];
    for i in 0..103 {
        let list = page.change_well(
            "page/own.ts",
            &format!("export const own: string = \"{i}\";\n"),
        );
        numbers.push(list["number"].as_u64().unwrap());
    }
    let (list, last) = (page.list(), numbers[102]);
    assert_eq!((changes(&list), &list["from"]), (100, &numbers[2].into()));
    for old in [first, numbers[1]] {
        assert_eq!(page.ask(old), format!("reload well {last}"));
    }
    let own = |i: usize| format!("/page/own.ts?v={}", numbers[i]);
    let told = format!("keep well {last} {} /page/main.ts?v={last}", own(102));
    assert_eq!(page.ask(numbers[2]), told);
    // What a page of a change that is kept has, it can still ask for.
    assert_eq!(page.ask(own(1)), "null");
    assert!(page.ask(own(2)).contains("own"));
    assert!(page.ask("/src/mark.ts").contains("mark"));
    // The texts are those of the list, and the few that the one before it named last.
    let names = std::fs::read_dir(&page.script).unwrap();
    let names = names.map(|f| f.unwrap().file_name().into_string().unwrap());
    let texts = names.filter(|n| n.ends_with(".js")).count();
    let listed = list["files"].as_object().unwrap().len();
    assert!(texts <= listed + 3, "{texts} for {listed}");
}

/// A module that is imported no more isn't told of, and is another when it is imported again: what it imports
/// changed meanwhile.
#[test]
fn a_module_that_went_comes_back_as_it_is_now() {
    let page = Page::start(&[]);
    let n = page.list()["number"].as_u64().unwrap();
    let hello = "import { mark } from \"./mark\";
export function hello(s: string): string { return s + mark(); }
";
    page.change("src/hello.ts", &format!("{hello}// 2\n"));
    let without = "import { mark } from \"../src/mark\";
declare const document: any;
document.title = mark();
";
    let main = std::fs::read_to_string(page.dir.path().join("page/main.ts")).unwrap();
    page.change("page/main.ts", without);
    let list = page.change("src/mark.ts", MARK);
    let now = list["number"].as_u64().unwrap();
    let told = format!("keep well {now} /src/mark.ts?v={now} /page/main.ts?v={now}");
    assert_eq!(page.ask(n), told);
    let back = page.change("page/main.ts", &main);
    let last = back["number"].as_u64().unwrap();
    let text = page.text(&back, &format!("/src/hello.ts?v={last}"));
    assert!(text.contains(&format!("/src/mark.ts?v={now}")), "{text}");
}

/// More errors than a pipe holds.
#[test]
fn a_long_list_of_errors_is_told() {
    let page = Page::start(&[]);
    let mut text = MARK.to_string();
    for i in 0..1500 {
        text += &format!("export function wrong{i}(): string {{ return {i}; }}\n");
    }
    page.save("src/mark.ts", &text);
    let list = page.once(|l| l["error"].is_string());
    let error = list["error"].as_str().unwrap().replace('\\', "/");
    assert!(error.len() > 70_000, "{}", error.len());
    assert!(error.contains("src/mark.ts:1501:"), "{error}");
}

/// A file that an import misses, in a folder that isn't there either.
#[test]
fn a_missing_file_in_a_new_folder_is_waited_for() {
    let page = Page::start(&[]);
    page.change("page/own.ts", "export { own } from \"./there/new\";\n");
    page.once(|l| l["error"].is_string());
    page.save("page/there/new.ts", "export const own: string = \"new\";\n");
    let list = page.once(|l| l["error"].is_null());
    assert_eq!(changes(&list), 1);
}

/// A package's module is at an address that no page of the program has; one that isn't Velt's to give is named
/// once.
#[test]
fn packages_have_addresses_of_their_own() {
    let dir = TestDir::new();
    write(
        dir.path(),
        "tiny/package.velt",
        "import type { Package } from \"velt/package\";
export const pkg: Package = { name: \"tiny\", version: \"0.1.0\" };
",
    );
    write(
        dir.path(),
        "tiny/src/lib.ts",
        "export { a } from \"./a\";\n",
    );
    write(
        dir.path(),
        "tiny/src/a.ts",
        "export const a: string = \"a\";\n",
    );
    let chunky = "node_modules/chunky";
    write(
        dir.path(),
        &format!("{chunky}/package.json"),
        r#"{"name":"chunky","version":"1.0.0","type":"module","main":"i.js","types":"i.d.ts"}"#,
    );
    write(
        dir.path(),
        &format!("{chunky}/i.js"),
        "export const c = 1;\n",
    );
    let types = "export declare const c: number;\n";
    write(dir.path(), &format!("{chunky}/i.d.ts"), types);
    write(
        dir.path(),
        "package.velt",
        "import type { Package } from \"velt/package\";
export const pkg: Package = {
  name: \"app\",
  version: \"0.1.0\",
  dependencies: { tiny: { path: \"./tiny\" } },
};
",
    );
    let own = "export { a as own } from \"tiny\";\nexport { c } from \"chunky\";\n";
    write(dir.path(), "page/own.ts", own);
    let page = Page::start_in(dir, &[]);
    let list = page.list();
    let own = page.text(&list, "/page/own.ts");
    assert!(
        own.contains("from \"/@/tiny\"") && own.contains("from \"chunky\""),
        "{own}"
    );
    assert!(page.text(&list, "/@/tiny").contains("from \"/@/tiny/a\""));
    let list = page.change("tiny/src/a.ts", "export const a: string = \"b\";\n");
    let n = list["number"].as_u64().unwrap();
    let first = list["changes"][0][1][0].as_str().unwrap();
    assert_eq!(first, format!("/@/tiny/a?v={n}"));
    let said = page.dev.transcript();
    assert_eq!(
        said.matches("`chunky` is left to the page").count(),
        1,
        "{said}"
    );
}

/// A name with a blank, a letter outside ASCII, or a sign that means something in a URL has the address that a
/// browser asks for (`new URL(name, page).pathname` in Node, where the name's own `#`, `?` and `%` are encoded). The one
/// that somebody can write in the page by hand stays as it is. An address of no module is said.
#[test]
fn a_module_is_at_the_address_a_browser_asks_for() {
    let mut names = vec![
        ("my list", "my%20list"),
        ("\u{fc}n\u{ef}", "%C3%BCn%C3%AF"),
        ("a#b", "a%23b"),
        ("100%", "100%25"),
        ("[id]", "[id]"),
        ("a+b&c=d;e,f@g!h'i(j)~k$l", "a+b&c=d;e,f@g!h'i(j)~k$l"),
    ];
    if cfg!(unix) {
        names.push(("what?", "what%3F"));
    }
    let dir = TestDir::new();
    let mut own = String::from("export const own: string = [");
    let mut imports = String::new();
    for (i, (name, _)) in names.iter().enumerate() {
        let text = format!("export const n{i}: string = \"{i}\";\n");
        write(dir.path(), &format!("page/{name}.ts"), &text);
        imports += &format!("import {{ n{i} }} from \"./{name}\";\n");
        own += &format!("n{i}, ");
    }
    write(
        dir.path(),
        "page/own.ts",
        &format!("{imports}{own}].join();\n"),
    );
    let page = Page::start_in(dir, &[]);
    let text = page.text(&page.list(), "/page/own.ts");
    for (i, (name, asked)) in names.iter().enumerate() {
        let address = format!("/page/{asked}.ts");
        assert!(text.contains(&format!("from \"{address}\"")), "{text}");
        let given = page.ask(&address);
        assert!(
            given.contains(&format!("const n{i} ")),
            "{address}: {given}"
        );
        // So has the one it gets when it changes, which `scriptChange` names.
        let list = page.change(
            &format!("page/{name}.ts"),
            &format!("export const n{i}: string = \"new {i}\";\n"),
        );
        let n = list["number"].as_u64().unwrap();
        let newer = format!("{address}?v={n}");
        assert!(page.ask(n - 1).contains(&newer), "{newer}");
        assert!(page.ask(&newer).contains(&format!("new {i}")), "{newer}");
    }
    assert!(!page.dev.transcript().contains("no module is at"));
    assert_eq!(page.ask("/page/none.ts"), "null");
    assert_eq!(page.ask("/favicon.ico"), "null");
    let said = page.dev.transcript();
    assert!(
        said.contains("velt dev: page: no module is at \"/page/none.ts\""),
        "{said}"
    );
    assert!(!said.contains("favicon"), "{said}");
}

fn a_missing_module_is_waited_for(mode: &[&str]) {
    let dir = TestDir::new();
    let text = "import { said } from \"./there/new\";\nconsole.log(\"said \" + said);\n";
    write(dir.path(), "main.velt", text);
    let dev = Dev::start(dir.path(), mode);
    dev.wait_stderr(Default::default(), "velt dev: build failed")
        .unwrap();
    write(
        dir.path(),
        "there/new.velt",
        "export const said: string = \"it\";\n",
    );
    assert_eq!(dev.stdout_after("said ").unwrap().trim(), "it");
}

#[test]
fn a_missing_module_in_a_new_folder_is_waited_for_in_the_jit() {
    a_missing_module_is_waited_for(&[]);
}

#[test]
fn a_missing_module_in_a_new_folder_is_waited_for_with_executables() {
    a_missing_module_is_waited_for(&["--exe"]);
}
