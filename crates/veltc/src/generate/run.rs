//! One round of generating: the host program for the generators a demand names, its input
//! (the requests and the type model), its output read back into generated modules.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use velt_common::{Diagnostic, Diagnostics, Span};
use velt_sema::generated::{spell, Demand, GenInstance};

use super::{cache, host, process, Declaring, Described, Generated, GeneratedText};
use crate::driver::Session;

/// One instance the host generated.
#[derive(Debug, Default)]
struct Written {
    key: String,
    function: String,
    args: Vec<u32>,
    body: Option<String>,
    helpers: String,
}

/// Run the generators for `demand`; `None` with the errors in `sess`.
pub(super) fn run(
    sess: &mut Session,
    modules: Declaring,
    demand: &Demand,
    round: u32,
    packages: Option<&vpm::PackageGraph>,
) -> Option<Generated> {
    let first_at = demand.requests.first().map_or(Span::DUMMY, |r| r.at);
    // One key per generator module (by its file), and one host per directory the generator
    // modules are imported from.
    let mut files: Vec<PathBuf> = vec![];
    let mut fn_keys: Vec<String> = vec![];
    let mut hosts: Vec<HostPlan> = vec![];
    // Only the generator modules of requested functions run (with every function of theirs: a
    // generator may ask for instances of the module's other functions).
    // A function std declares brings every generated function of its declaring module: the
    // host of std's generators is then one per set of std modules, not one per subset a program
    // happens to call (`JSON.parse` alone, `JSON.stringify` alone, both), so every program that
    // uses JSON shares it (and `velt cache warm` builds it once).
    let requested: Vec<(&str, &str)> = (demand.requests.iter())
        .map(|r| &demand.functions[r.function])
        .map(|f| (f.module.as_str(), f.generator.as_str()))
        .collect();
    let wanted = |module: &str, generator: &str| {
        let std_module = velt_common::std_modules::is_std(module);
        (requested.iter()).any(|&(m, g)| m == module && (std_module || g == generator))
    };
    for f in &demand.functions {
        let decl = modules.find(&f.module);
        let Some((file, _)) = decl.filter(|_| wanted(&f.module, &f.generator)) else {
            fn_keys.push(String::new());
            continue;
        };
        // Absolute: the host's root is put beside it, and the caches key hosts by that root, so
        // two projects' `main.velt` run from their own directories never share a host.
        let decl_path = vpm::relpath::absolute(&sess.sm.get(file).path);
        let Some((file, dir, spec)) = locate_generator(&decl_path, &f.generator, packages) else {
            let msg = format!("cannot find the generator module `{}`", f.generator);
            super::report(sess, Diagnostic::error(msg, f.generator_span));
            return None;
        };
        let i = files.iter().position(|k| *k == file).unwrap_or_else(|| {
            files.push(file);
            files.len() - 1
        });
        // Std's by their module: its host's source is then the same whatever the program asks
        // for first, and says what the host serves ([`super::shipped`]).
        let key = match velt_common::std_modules::is_std(&f.module) {
            true => spec.clone(),
            false => format!("g{i}"),
        };
        // A generator module has one host, which serves all its functions, also where files of two directories
        // declare them (#6955): a request goes to the host of its module.
        let own = |h: &HostPlan| h.imports.iter().any(|(k, _)| *k == key);
        let h = (hosts.iter().position(own))
            .or_else(|| hosts.iter().position(|h| h.dir == dir))
            .unwrap_or_else(|| {
                hosts.push(HostPlan {
                    dir,
                    imports: vec![],
                    entries: vec![],
                });
                hosts.len() - 1
            });
        let host = &mut hosts[h];
        if !host.imports.iter().any(|(k, _)| *k == key) {
            host.imports.push((key.clone(), spec));
        }
        if !host.entries.contains(&(key.clone(), f.function.clone())) {
            host.entries.push((key.clone(), f.function.clone()));
        }
        fn_keys.push(key);
    }
    let prefix = format!("__gen_r{round}_");
    let request_names: Vec<String> = (demand.requests.iter().enumerate())
        .map(|(i, r)| format!("{prefix}{i}_{}", demand.functions[r.function].function))
        .collect();
    let types = model_json(&demand.model);
    let functions: Vec<Value> = (demand.functions.iter().zip(&fn_keys))
        .map(|(f, key)| {
            json!({
                "generator": key,
                "function": f.function,
                "params": f.params.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut written: Vec<(String, Written)> = (demand.requests.iter().zip(&request_names))
        .map(|(r, name)| {
            let w = Written {
                key: fn_keys[r.function].clone(),
                function: demand.functions[r.function].function.clone(),
                args: r.type_args.clone(),
                ..Written::default()
            };
            (name.clone(), w)
        })
        .collect();
    let mut outputs = vec![];
    let mut generator_files: Vec<String> = vec![];
    for host in hosts.into_iter().map(HostPlan::sorted) {
        let requests: Vec<Value> = (demand.requests.iter().zip(&request_names))
            .filter(|(r, _)| host.imports.iter().any(|(k, _)| *k == fn_keys[r.function]))
            .map(|(r, name)| {
                json!({
                    "name": name,
                    "generator": fn_keys[r.function],
                    "function": demand.functions[r.function].function,
                    "typeArgs": r.type_args,
                })
            })
            .collect();
        let Some(first) = (demand.requests.iter())
            .find(|r| host.imports.iter().any(|(k, _)| *k == fn_keys[r.function]))
        else {
            continue;
        };
        let input = json!({
            "prefix": prefix,
            "types": types,
            "functions": functions,
            "requests": requests,
        });
        let src = host.source();
        let f = &demand.functions[first.function];
        let failing = Failing {
            generator: &f.generator,
            instance: instance_display(demand, &f.function, &first.type_args),
            at: first.at,
        };
        let (out, files) = run_host(sess, &host, &src, input, packages, failing)?;
        outputs.push(out);
        for f in files {
            if !generator_files.contains(&f) {
                generator_files.push(f);
            }
        }
    }
    let mut errors: Diagnostics = vec![];
    for output in &outputs {
        let read = parse_frames(
            output,
            (&mut written, &mut errors),
            (demand, &fn_keys),
            first_at,
        );
        if let Err(msg) = read {
            let d = Diagnostic::error("a generator's output could not be read", first_at)
                .with_note(msg);
            super::report(sess, d);
            return None;
        }
    }
    if !errors.is_empty() {
        // An instance a generator refused is asked for again by each later round: one report.
        for e in errors {
            let primary = |d: &Diagnostic| d.labels.first().map(|l| l.span);
            let same = |d: &Diagnostic| {
                d.message == e.message && d.notes == e.notes && primary(d) == primary(&e)
            };
            if !sess.diagnostics.iter().any(same) {
                super::report(sess, e);
            }
        }
        return None;
    }
    // The code, per declaring module.
    let mut modules_out: Vec<(String, String)> = vec![];
    let mut accesses: Vec<(String, Vec<String>)> = vec![];
    let mut instances = vec![];
    let mut described = vec![];
    for (name, w) in &written {
        let Some(fi) = (demand.functions.iter().zip(&fn_keys))
            .position(|(f, k)| *k == w.key && f.function == w.function)
        else {
            continue;
        };
        let f = &demand.functions[fi];
        let spellings: Vec<&str> = (w.args.iter())
            .map(|a| demand.model.types[*a as usize].spelling.as_str())
            .collect();
        let subst = |t: &str| {
            let mut t = t.to_string();
            for (i, s) in spellings.iter().enumerate() {
                t = t.replace(&spell::param_placeholder(i as u32), s);
            }
            t
        };
        let module_text = modules_out.iter().find(|(m, _)| *m == f.module);
        let start = module_text.map_or(0, |(_, t)| t.len()) as u32;
        let displays: Vec<&str> = (w.args.iter())
            .map(|a| demand.model.types[*a as usize].display.as_str())
            .collect();
        let mut text = format!(
            "\n// {} for {}<{}>\n",
            f.generator,
            f.function,
            displays.join(", ")
        );
        let type_args: Vec<String> = spellings.iter().map(|s| s.to_string()).collect();
        let params: Vec<String> = (f.params.iter())
            .map(|(p, t)| format!("{p}: {}", subst(t)))
            .collect();
        let asyncness = if f.is_async { "async " } else { "" };
        let throws = f
            .throws
            .as_ref()
            .map_or(String::new(), |t| format!(" throws {}", subst(t)));
        text.push_str(&format!(
            "{asyncness}function {name}({}): {}{throws} {{\n{}}}\n",
            params.join(", "),
            subst(&f.ret),
            w.body.as_deref().unwrap_or("")
        ));
        if !w.helpers.is_empty() {
            text.push_str(&w.helpers);
            text.push('\n');
        }
        match modules_out.iter_mut().find(|(m, _)| *m == f.module) {
            Some((_, t)) => t.push_str(&text),
            None => modules_out.push((f.module.clone(), text)),
        }
        let at = (demand.requests.iter().zip(&request_names))
            .find(|(_, n)| *n == name)
            .map_or(first_at, |(r, _)| r.at);
        let desc = format!(
            "`{}<{}>` by `{}`",
            f.function,
            displays.join(", "),
            f.generator
        );
        let end = modules_out
            .iter()
            .find(|(m, _)| *m == f.module)
            .map_or(0, |(_, t)| t.len()) as u32;
        described.push(Described {
            module: f.module.clone(),
            range: (start, end),
            what: desc,
            at,
        });
        // A requested instance is found again by its key; one a generator asked for, with
        // the module of the instance that asked.
        let fingerprint = (demand.requests.iter().zip(&request_names))
            .find(|(_, n)| *n == name)
            .map_or(String::new(), |(r, _)| r.fingerprint.clone());
        instances.push(GenInstance {
            module: f.module.clone(),
            function: f.function.clone(),
            type_args,
            body: name.clone(),
            // Set by the driver, which names the generated module.
            body_module: String::new(),
            fingerprint,
        });
        let access = reachable_types(&demand.model, &w.args);
        match accesses.iter_mut().find(|(m, _)| *m == f.module) {
            Some((_, a)) => {
                for q in access {
                    if !a.contains(&q) {
                        a.push(q);
                    }
                }
            }
            None => accesses.push((f.module.clone(), access)),
        }
    }
    Some(Generated {
        modules: (modules_out.into_iter())
            .map(|(declaring, text)| {
                let access = (accesses.iter().find(|(m, _)| *m == declaring))
                    .map(|(_, a)| a.clone())
                    .unwrap_or_default();
                GeneratedText {
                    declaring,
                    text,
                    access,
                }
            })
            .collect(),
        instances,
        described,
        generator_files,
    })
}

/// The qualified names of the declared classes and structs that model types `roots` reach:
/// the types whose access code generated for them has.
fn reachable_types(model: &velt_sema::generated::model::Model, roots: &[u32]) -> Vec<String> {
    let mut seen: Vec<u32> = roots.to_vec();
    let mut out = vec![];
    let mut next = 0;
    while next < seen.len() {
        let Some(t) = model.types.get(seen[next] as usize) else {
            next += 1;
            continue;
        };
        next += 1;
        // The prelude's collections are declared classes too (their entries are their structure);
        // a `Record` and a `Set` hold theirs in a `Map`.
        // So is `JsonValue`, whose structure is private (its JSON content: its private
        // `deepEquals` compares it).
        let json_value = velt_common::std_item!(prelude_json_value, "JsonValue");
        let declared = matches!(t.kind, "class" | "struct" | "map" | "record" | "set")
            || (t.kind == "opaque" && t.qualified_name == json_value);
        if declared && !t.qualified_name.is_empty() {
            out.push(t.qualified_name.clone());
        }
        let map = velt_common::std_item!(prelude_map, "Map");
        if matches!(t.kind, "record" | "set") && !out.iter().any(|q| q == map) {
            out.push(map.to_string());
        }
        let refs = (t.args.iter().chain(&t.arms).chain(&t.subclasses))
            .chain(&t.generic_subclasses)
            .copied()
            .chain(t.base)
            .chain(t.fields.iter().map(|f| f.ty));
        for r in refs {
            if !seen.contains(&r) {
                seen.push(r);
            }
        }
    }
    out
}

/// One host program: the generator modules it imports (`(key, specifier)`) from a virtual root
/// in `dir`, and the generated functions it serves (`(key, function)`).
struct HostPlan {
    dir: PathBuf,
    imports: Vec<(String, String)>,
    entries: Vec<(String, String)>,
}

impl HostPlan {
    /// Its imports and entries in one order.
    fn sorted(mut self) -> HostPlan {
        self.imports.sort();
        self.entries.sort();
        self
    }

    fn source(&self) -> String {
        let mut src = String::from("import { serve } from \"velt/generate\";\n");
        for (i, (_, spec)) in self.imports.iter().enumerate() {
            src.push_str(&format!("import * as g{i} from {spec:?};\n"));
        }
        src.push_str("\nfunction main() {\n  serve([\n");
        for (key, function) in &self.entries {
            let i = self.imports.iter().position(|(k, _)| k == key);
            let i = i.unwrap_or_else(|| panic!("ICE: generator {key} is not imported"));
            src.push_str(&format!(
                "    {{ key: {key:?}, fn: {function:?}, run: g{i}.{function} }},\n"
            ));
        }
        src.push_str("  ]);\n}\n");
        src
    }
}

/// The generator module `spec` names, resolved like an import of the declaring module at
/// `decl` (a relative path, a package's module or a std module): its file, the directory its
/// host's root is put in and the specifier the host imports it by. The host's root sits beside
/// the declaring module, so it imports the generator by the same specifier; a std generator is
/// imported as the std module it is (`velt/…`).
fn locate_generator(
    decl: &Path,
    spec: &str,
    packages: Option<&vpm::PackageGraph>,
) -> Option<(PathBuf, PathBuf, String)> {
    let std_root = velt_loader::std_root();
    let resolver = packages.map(|g| g as &dyn velt_loader::PackageResolver);
    let file = velt_loader::resolve_module(spec, decl, std_root.as_deref(), resolver, None)?;
    if let Some(std) = std_root
        .as_deref()
        .filter(|s| velt_loader::in_std(&file, s))
    {
        let rel = vpm::relpath::relative(&file, std);
        let module = velt_loader::module_path(&rel).to_string();
        return Some((file, std.to_path_buf(), format!("velt/{module}")));
    }
    Some((file, decl.parent()?.to_path_buf(), spec.to_string()))
}

/// The generator a failed host run is blamed on, the instance it ran for and the call that
/// needed it.
struct Failing<'a> {
    generator: &'a str,
    instance: String,
    at: Span,
}

/// `fn<T, U>` for an instance of `function` at model types `args`.
pub(super) fn instance_display(demand: &Demand, function: &str, args: &[u32]) -> String {
    let displays: Vec<&str> = (args.iter())
        .filter_map(|a| demand.model.types.get(*a as usize))
        .map(|t| t.display.as_str())
        .collect();
    format!("{function}<{}>", displays.join(", "))
}

/// A host's standard output, and the marker its records start with.
struct HostOutput {
    marker: String,
    out: Vec<u8>,
}

/// Run the host `plan` (source `src`) on `input`, from the output cache when it has the
/// answer: its output and the files its build read. `None` with the error in `sess`
/// (`failing`: the generator to blame and the call that needed it).
fn run_host(
    sess: &mut Session,
    plan: &HostPlan,
    src: &str,
    mut input: Value,
    packages: Option<&vpm::PackageGraph>,
    failing: Failing,
) -> Option<(HostOutput, Vec<String>)> {
    let Failing {
        generator,
        instance,
        at,
    } = failing;
    let host_root = plan.dir.join("__velt_generate_host.velt");
    // The key leaves out the marker, which is new for every run.
    let key = cache::output_key(&host_root, src, &input.to_string());
    if let Some((entry, files)) = key.as_ref().and_then(cache::cached_output) {
        if let Some(out) = split_marker(entry) {
            return Some((out, files));
        }
    }
    if super::guard::building(sess.generator_build) {
        let msg = "generators need generated code to be built, in a cycle";
        super::report(sess, Diagnostic::error(msg, at));
        return None;
    }
    let marker = new_marker();
    input["marker"] = Value::String(marker.clone());
    let input = input.to_string();
    let verbose = sess.verbose;
    let ran = host::run(&host_root, src, &plan.entries, packages, (&input, verbose));
    match ran {
        Ok((out, files)) => {
            if let Some(key) = &key {
                let mut entry = format!("{marker}\n").into_bytes();
                entry.extend_from_slice(&out);
                cache::store_output(key, &entry, &files);
            }
            Some((HostOutput { marker, out }, files))
        }
        Err(process::RunError::TimedOut(limit)) => {
            let msg = format!(
                "the generator `{generator}` did not finish within {}",
                process::show_duration(limit)
            );
            let d = Diagnostic::error(msg, at)
                .with_note(format!(
                    "it was generating `{instance}`; its process was stopped"
                ))
                .with_note(format!(
                    "`{}=<seconds>` sets how long a generator may run",
                    process::TIMEOUT_ENV
                ));
            super::report(sess, d);
            None
        }
        Err(process::RunError::Failed(msg)) => {
            let d =
                Diagnostic::error(format!("the generator `{generator}` failed"), at).with_note(msg);
            super::report(sess, d);
            None
        }
    }
}

/// A cached output: its first line is the marker of its records.
fn split_marker(mut entry: Vec<u8>) -> Option<HostOutput> {
    let nl = entry.iter().position(|&b| b == b'\n')?;
    let marker = String::from_utf8(entry[..nl].to_vec()).ok()?;
    entry.drain(..=nl);
    Some(HostOutput { marker, out: entry })
}

/// A marker no generator can guess (it never sees the compiler's input, which holds it): 128
/// bits from the process's random hash keys, the time and a counter.
fn new_marker() -> String {
    use std::hash::{BuildHasher, Hasher};
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let word = |salt: u64| {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(salt);
        h.write_u64(n);
        h.write_u128(now);
        h.write_u32(std::process::id());
        h.finish()
    };
    format!("{:016x}{:016x}", word(1), word(2))
}

fn model_json(m: &velt_sema::generated::model::Model) -> Value {
    let opt = |o: Option<u32>| o.map_or(-1, i64::from);
    Value::Array(
        m.types
            .iter()
            .map(|t| {
                json!({
                    "kind": t.kind,
                    "display": t.display,
                    "qualifiedName": t.qualified_name,
                    "spelling": t.spelling,
                    "repr": t.repr,
                    "args": t.args,
                    "arms": t.arms,
                    "armOrder": t.arm_order,
                    "fields": t.fields.iter().map(|f| json!({
                        "name": f.name,
                        "type": f.ty,
                        "optional": f.optional,
                        "readonly": f.readonly,
                        "private": f.private,
                        "esPrivate": f.es_private,
                        "hasDefault": f.has_default,
                        "isGetter": f.getter,
                        "stdPrivate": f.std_private,
                        "via": f.via.map_or(-1, i64::from),
                        "at": f.at,
                    })).collect::<Vec<_>>(),
                    "keyOrder": t.key_order,
                    "perObject": t.per_object,
                    "base": opt(t.base),
                    "subclasses": t.subclasses,
                    "genericSubclasses": t.generic_subclasses,
                    "members": t.members.iter().map(|m| json!({
                        "name": m.name,
                        "value": m.value,
                    })).collect::<Vec<_>>(),
                    "literal": t.literal,
                    "mayBeProxy": t.may_be_proxy,
                    "keepsKeys": t.keeps_keys,
                    "hasGetters": t.has_getters,
                    "hasProperties": t.has_properties,
                    "classValue": t.class_value,
                    "dynamic": t.dynamic,
                    "privateField": t.private_field,
                    "ctorAccess": t.ctor_access,
                    "factories": t.factories,
                    "methods": t.methods.iter().map(|m| json!({
                        "name": m.name,
                        "params": m.params,
                        "ret": m.ret,
                    })).collect::<Vec<_>>(),
                    "at": opt(t.at),
                })
            })
            .collect(),
    )
}

/// Read the host's records (`#<marker> <kind> <args…> <length>\n<text>\n`) wherever they
/// start: what a generator printed between them is skipped, and cannot start one.
fn parse_frames(
    output: &HostOutput,
    (written, errors): (&mut Vec<(String, Written)>, &mut Diagnostics),
    (demand, fn_keys): (&Demand, &[String]),
    first_at: Span,
) -> Result<(), String> {
    let out = &output.out[..];
    let start = format!("#{} ", output.marker);
    let mut pos = 0;
    let mut done = false;
    // Where the errors of the last `#error` record start (its labels follow it).
    let mut last_error = errors.len();
    while let Some(at) = find(&out[pos..], start.as_bytes()) {
        let header_start = pos + at + start.len();
        let end = (out[header_start..].iter().position(|&b| b == b'\n'))
            .map(|i| header_start + i)
            .ok_or("a record without a header line")?;
        let header = std::str::from_utf8(&out[header_start..end]).map_err(|e| e.to_string())?;
        let mut words: Vec<&str> = header.split(' ').collect();
        let len: usize = words
            .pop()
            .and_then(|l| l.parse().ok())
            .ok_or("a record without a length")?;
        let text_start = end + 1;
        let text_end = (text_start.checked_add(len)).ok_or("a record longer than the output")?;
        let text = out
            .get(text_start..text_end)
            .ok_or("a record shorter than its length")?;
        let text = String::from_utf8_lossy(text).into_owned();
        pos = text_end;
        let find = |written: &mut Vec<(String, Written)>, name: &str| {
            written.iter().position(|(n, _)| n == name)
        };
        match words.as_slice() {
            ["done"] => done = true,
            ["files"] => {}
            ["instance", name, key, function, args @ ..] if args.len() <= 1 => {
                // Only an instance of a generated function of the same generator, at types of
                // the model, can be generated.
                let generated = (demand.functions.iter().zip(fn_keys))
                    .any(|(f, k)| k == key && f.function == *function);
                if !generated {
                    return Err(format!(
                        "an instance of `{function}`, not a generated function"
                    ));
                }
                let args = (args.first().into_iter())
                    .flat_map(|a| a.split(',').filter(|a| !a.is_empty()))
                    .map(|a| a.parse::<u32>().map_err(|e| e.to_string()))
                    .collect::<Result<Vec<_>, _>>()?;
                if args.iter().any(|a| *a as usize >= demand.model.types.len()) {
                    return Err(format!("an instance of `{function}` at an unknown type"));
                }
                let w = Written {
                    key: key.to_string(),
                    function: function.to_string(),
                    args,
                    ..Written::default()
                };
                written.push((name.to_string(), w));
            }
            ["body", name] => {
                let i = find(written, name).ok_or("a body of an unknown instance")?;
                written[i].1.body = Some(text);
            }
            ["helper", name] => {
                let i = find(written, name).ok_or("a helper of an unknown instance")?;
                written[i].1.helpers = text;
            }
            ["error", name, at] => {
                let at: i64 = at.parse().map_err(|_| "a bad location")?;
                // `-1`: at each call that needs the instance (its root request's, for an
                // instance a generator asked for).
                let calls = (written.iter().position(|(n, _)| n == name))
                    .and_then(|i| demand.requests.get(i))
                    .map_or_else(|| vec![first_at], |r| r.sites.clone());
                let spans = match usize::try_from(at)
                    .ok()
                    .and_then(|a| demand.model.spans.get(a).copied())
                {
                    Some(span) => vec![span],
                    None => calls,
                };
                // The first line is the message, each further line a note.
                last_error = errors.len();
                for span in spans {
                    let mut lines = text.lines();
                    let mut d = Diagnostic::error(lines.next().unwrap_or(""), span);
                    for note in lines.filter(|l| !l.is_empty()) {
                        d = d.with_note(note);
                    }
                    errors.push(d);
                }
            }
            ["label", _, at] => {
                // A label of the error before it, at a location of the model.
                let at: usize = at.parse().map_err(|_| "a bad location")?;
                let span = (demand.model.spans.get(at).copied()).ok_or("a bad location")?;
                for d in &mut errors[last_error..] {
                    d.labels.push(velt_common::Label {
                        span,
                        message: text.clone(),
                    });
                }
            }
            _ => return Err(format!("an unknown record `{header}`")),
        }
    }
    if !done {
        return Err("the generator host stopped before it finished".into());
    }
    Ok(())
}

/// Where `needle` first occurs in `hay`.
fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
