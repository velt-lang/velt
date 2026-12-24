//! Every text `gpuCode` prints in the goldens (`tests/golden/std/gpu_*.out`, a line of JSON for each
//! value, written by `_gpu_shown.velt`) is valid WGSL, with what a library adds around it: the
//! declarations of its buffers and an entry point, made from the description alone.

use std::fmt::Write as _;
use std::path::Path;

use serde_json::Value;

/// `code`'s items, the buffers it names, and an entry point that calls it. `block` is what
/// `gpuBlock` gives for its values, if the golden prints it.
fn module(code: &Value, block: Option<&Value>) -> String {
    let text = |v: &Value| v.as_str().expect("a string").to_string();
    let list = |v: &Value| v.as_array().expect("an array").clone();
    let mut out = String::new();
    for item in list(&code["items"]) {
        out += &text(&item["text"]);
        out += "\n";
    }
    let (mut fields, mut args, mut binding) = (String::new(), vec![], 0);
    for p in list(&code["params"]) {
        let (symbol, stored) = (text(&p["symbol"]), text(&p["type"]["stored"]));
        if p["kind"] == "buffer" {
            let mode = if p["written"] == true {
                "read_write"
            } else {
                "read"
            };
            writeln!(
                out,
                "@group(0) @binding({binding}) var<storage, {mode}> {symbol}: array<{stored}>;"
            )
            .expect("written to a string");
            binding += 1;
            continue;
        }
        if p["kind"] == "texture" || p["kind"] == "sampler" {
            writeln!(
                out,
                "@group(0) @binding({binding}) var {symbol}: {};",
                stored.replace("{format}", "rgba16float")
            )
            .expect("written to a string");
            binding += 1;
            continue;
        }
        write!(fields, "{symbol}: {stored}, ").expect("written to a string");
        args.push(match p["type"]["name"] == "bool" {
            true => format!("gpu_block.{symbol} != 0u"),
            false => format!("gpu_block.{symbol}"),
        });
    }
    let mut variable = "gpu_block".to_string();
    if let Some(block) = block {
        (variable, fields) = (text(&block["variable"]), text(&block["members"]));
        // The number of the run is none of the block's values.
        let mut values = list(&block["fields"]).into_iter();
        let given = list(&code["params"]);
        let given = given.iter().filter(|p| p["kind"] == "value");
        args = given
            .map(|p| match p["index"] == true {
                true => "0u".into(),
                false => text(&values.next().expect("a value for each parameter")),
            })
            .collect();
    }
    if !fields.is_empty() {
        out += &format!("struct gpu_Block {{ {fields} }}\n");
        out += &format!("@group(0) @binding({binding}) var<uniform> {variable}: gpu_Block;\n");
    }
    // The number of the run, after the parameters.
    if !code["loop"].is_null() {
        args.push("0u".into());
        if code["loop"]["row"].is_string() {
            args.push("0u".into());
        }
    }
    let (name, args) = (text(&code["symbol"]), args.join(", "));
    let keep = if code["result"].is_null() { "" } else { "_ = " };
    out + &format!("@compute @workgroup_size(64) fn gpu_main() {{ {keep}{name}({args}); }}\n")
}

fn validate(wgsl: &str) -> Result<(), String> {
    let module = naga::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
    let (flags, caps) = Default::default();
    (naga::valid::Validator::new(flags, caps).validate(&module))
        .map(|_| ())
        .map_err(|e| e.emit_to_string(wgsl))
}

#[test]
fn every_printed_text_is_valid_wgsl() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/std");
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).expect("the goldens").flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !(name.starts_with("gpu_") && name.ends_with(".out")) {
            continue;
        }
        let out = std::fs::read_to_string(entry.path()).expect("a golden's output");
        let json = |line| -> Value { serde_json::from_str(line).expect("the line is JSON") };
        let blocks: Vec<Value> = (out.lines())
            .filter(|l| l.starts_with("{\"block\":"))
            .map(json)
            .collect();
        for line in out.lines().filter(|l| l.starts_with("{\"target\":")) {
            let code = json(line);
            let block = blocks.iter().find(|b| b["block"] == code["name"]);
            let wgsl = module(&code, block);
            if let Some(dir) = std::env::var_os("VELT_GPU_CHECK_KEEP") {
                // For another validator.
                let file = format!("{name}.{}.wgsl", code["symbol"].as_str().expect("a string"));
                std::fs::write(Path::new(&dir).join(file), &wgsl).expect("written");
            }
            if let Err(e) = validate(&wgsl) {
                panic!("{name}: {}:\n{e}\n{wgsl}", code["name"]);
            }
            checked += 1;
        }
    }
    // The values the goldens print today: fewer means a golden isn't read any more.
    assert!(checked >= 42, "only {checked} texts were found");
}

#[test]
fn a_text_with_a_mistake_is_refused() {
    assert!(validate("fn move(x: f32) {}").is_err());
    assert!(validate("fn f(x: i32) -> i32 { return x / 0i; }").is_err());
    assert!(validate("fn f(x: i32) -> u32 { return x; }").is_err());
}
