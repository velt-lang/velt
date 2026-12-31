//! `velt dev --js`: the folder a program finds its page's script in, after each kind of save. The page is
//! read by its texts; nothing here waits for a time, only for what `velt dev` says or writes.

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

struct Page {
    dir: TestDir,
    dev: Dev,
    script: PathBuf,
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

impl Page {
    fn start(mode: &[&str]) -> Page {
        let dir = TestDir::new();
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
            (
                "main.velt",
                "console.log(\"script \" + (process.env.VELT_DEV_SCRIPT ?? \"none\"));
setInterval(() => {}, 1000);
",
            ),
        ] {
            write(dir.path(), file, text);
        }
        let mut args = mode.to_vec();
        args.extend(["--js", "page/main.ts"]);
        let dev = Dev::start(dir.path(), &args);
        let script = dev.stdout_after("script ").unwrap();
        Page {
            dir,
            dev,
            script: script.trim().into(),
        }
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
    assert_eq!((&first["number"], changes(&first)), (&0.into(), 0));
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
