//! Every text `gpuCode` prints in the goldens (`tests/golden/std/gpu_*.out`, a line of JSON for each
//! value, written by `_gpu_shown.velt`) is valid WGSL, with what a library adds around it: the
//! declarations of its buffers and an entry point, made from the description alone.

use std::fmt::Write as _;
use std::path::Path;

use serde_json::Value;

/// `code`'s items, the buffers it names, and an entry point that calls it. `block` is what
/// `gpuBlock` gives for its values, if the golden prints it.
fn module(code: &Value, block: Option<&Value>, passed: Option<&Value>) -> String {
    let text = |v: &Value| v.as_str().expect("a string").to_string();
    let list = |v: &Value| v.as_array().expect("an array").clone();
    let mut out = String::new();
    for item in list(&code["items"]) {
        out += &text(&item["text"]);
        out += "\n";
    }
    if list(&code["items"])
        .iter()
        .any(|i| i["symbol"] == "velt_at")
    {
        out +=
            "@group(1) @binding(0) var<storage, read_write> velt_faults: array<atomic<u32>, 5>;\n";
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
        for more in ["row", "layer"] {
            args.extend(code["loop"][more].is_string().then(|| "0u".into()));
        }
    }
    if let Some(passed) = passed {
        return out + &passing_entry(code, &args, passed);
    }
    if block.is_some_and(|b| b["pixelOnly"] == true) {
        let uniform = list(&block.expect("it is one")["uniform"]);
        return out + &pixel_entry(code, &args, &uniform);
    }
    let (name, args) = (text(&code["symbol"]), args.join(", "));
    let keep = if code["result"].is_null() { "" } else { "_ = " };
    out + &format!("@compute @workgroup_size(64) fn gpu_main() {{ {keep}{name}({args}); }}\n")
}

/// An entry point that colours pixels, for a function that asks for one. Numbers and vectors come from
/// the vertices, and so differ between two pixels; structs from the block, and numbers and `bool`s that
/// are `uniform` from constants of the pipeline, as the description asks.
fn pixel_entry(code: &Value, args: &[String], uniform: &[Value]) -> String {
    let given = code["params"].as_array().expect("an array").iter();
    let given = given.filter(|p| p["kind"] == "value");
    let (mut constants, mut inputs, mut passed) = (String::new(), vec![], vec![]);
    for (p, arg) in given.zip(args) {
        let ty = p["type"]["name"].as_str().expect("a string");
        if uniform.contains(&p["name"]) && matches!(ty, "bool" | "f32" | "i32" | "u32") {
            let k = passed.len();
            constants += &format!("override gpu_constant_{k}: {ty};\n");
            passed.push(format!("gpu_constant_{k}"));
        } else if ty == "f32" || ty.starts_with("vec") {
            let k = inputs.len();
            inputs.push(format!("@location({k}) gpu_{k}: {ty}"));
            passed.push(format!("gpu_{k}"));
        } else {
            passed.push(arg.clone());
        }
    }
    let name = code["symbol"].as_str().expect("a string");
    let call = format!("{name}({})", passed.join(", "));
    let body = match code["result"]["name"] == "vec4<f32>" {
        true => format!("return {call};"),
        false => format!("_ = {call}; return vec4<f32>();"),
    };
    format!(
        "{constants}@fragment fn gpu_main({}) -> @location(0) vec4<f32> {{ {body} }}\n",
        inputs.join(", ")
    )
}

/// An entry point that hands on what the function returns, by the texts `gpuPassed` gives, and a
/// function that takes it as the one behind it would.
fn passing_entry(code: &Value, args: &[String], passed: &Value) -> String {
    let text = |k: &str| passed[k].as_str().expect("a string");
    let (members, give, take) = (text("members"), text("give"), text("take"));
    let output = give.split('(').next().expect("a name");
    let stage = match members.contains("@builtin(position)") {
        true => "@vertex",
        false => "@fragment",
    };
    let (name, args) = (code["symbol"].as_str().expect("a string"), args.join(", "));
    let result = code["result"]["name"].as_str().expect("a type");
    format!(
        "struct {output} {{\n{members}}}\n\
         {stage} fn gpu_main() -> {output} {{ let gpu_result = {name}({args}); return {give}; }}\n\
         fn gpu_taken(gpu_in: {output}) -> {result} {{ return {take}; }}\n"
    )
}

/// `wgsl` with `line`, a declaration in uniform memory that `gpuUniformArray` gave the type of, in the
/// place of that in a storage buffer.
fn in_uniform(wgsl: &str, line: &str) -> String {
    let (name, _) = line.split_once(": ").expect("a type");
    let storage = name.replace("var<uniform>", "var<storage, read>");
    let change = |l: &str| match l.split_once(&storage) {
        Some((binding, rest)) if rest.starts_with(':') => format!("{binding}{line}\n"),
        _ => format!("{l}\n"),
    };
    wgsl.lines().map(change).collect()
}

/// Each struct of the program that lies in memory has its fields one behind the other, as Velt's memory
/// has them. One that is only a value may have any.
fn without_gaps(module: &naga::Module) -> Result<(), String> {
    let mut within: Vec<_> = module.global_variables.iter().map(|(_, v)| v.ty).collect();
    while let Some(ty) = within.pop() {
        let ty = &module.types[ty];
        let (members, span) = match &ty.inner {
            naga::TypeInner::Struct { members, span } => (members, *span),
            naga::TypeInner::Array { base, .. } => {
                within.push(*base);
                continue;
            }
            _ => continue,
        };
        within.extend(members.iter().map(|m| m.ty));
        let name = ty.name.clone().unwrap_or_default();
        // The library's own.
        if name.starts_with("gpu_") {
            continue;
        }
        let mut end = 0;
        for m in members {
            if m.offset != end {
                let field = m.name.clone().unwrap_or_default();
                return Err(format!("{name}.{field} lies at {}, not at {end}", m.offset));
            }
            end += module.types[m.ty].inner.size(module.to_ctx());
        }
        if span != end {
            return Err(format!("{name} has {span} bytes, not {end}"));
        }
    }
    Ok(())
}

fn validate(wgsl: &str) -> Result<(), String> {
    let module = naga::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
    without_gaps(&module)?;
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
        let all = |what: &str| -> Vec<Value> {
            let lines = out.lines().filter(|l| l.starts_with(what));
            lines.map(json).collect()
        };
        let (blocks, passed) = (all("{\"block\":"), all("{\"passed\":"));
        for line in out.lines().filter(|l| l.starts_with("{\"target\":")) {
            let code = json(line);
            let block = blocks.iter().find(|b| b["block"] == code["name"]);
            let passed = passed.iter().find(|p| p["passed"] == code["name"]);
            let mut wgsl = module(&code, block, passed);
            for line in out.lines().filter(|l| l.starts_with("var<uniform> ")) {
                wgsl = in_uniform(&wgsl, line);
            }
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
    assert!(checked >= 102, "only {checked} texts were found");
}

#[test]
fn a_text_with_a_mistake_is_refused() {
    assert!(validate("fn move(x: f32) {}").is_err());
    assert!(validate("fn f(x: i32) -> i32 { return x / 0i; }").is_err());
    assert!(validate("fn f(x: i32) -> u32 { return x; }").is_err());
    let gap = "struct S { a: f32, b: vec3<f32> }
        @group(0) @binding(0) var<storage, read> xs: array<S>;";
    assert_eq!(validate(gap), Err("S.b lies at 16, not at 4".into()));
    // No memory holds it.
    assert_eq!(validate("struct S { a: f32, b: vec3<f32> }"), Ok(()));
    // What `gpuUniformArray` refuses.
    let late =
        "struct I { a: vec4<f32> } struct V { x: f32, y: f32, z: f32 } struct S { a: f32, v: V }
        @group(0) @binding(0) var<uniform> xs: array<S, 4>;
        @compute @workgroup_size(1) fn main() { _ = xs[1].v.x; }";
    assert!(validate(late).is_err());
}
