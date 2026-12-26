//! Functions of std that an object defines, declared in the program (linked.rs). The object's part
//! is played by a lowering of the same program.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use crate::fingerprint::{Canon, Mode};
use crate::vir::{Function, Linkage, Program};
use crate::{
    declare_linked, lower_checked, Found, Kept, KeptAndMade, KeptFunctions, KeptVersion,
    LowerOptions, PassEnd,
};
use velt_sema::hir;

/// A free function and a method of std with byte arrays, one that throws, one that returns an
/// object and one an option.
const PROGRAM: &str = "import { sha256Hex, hmacSha256, Sha512 } from \"velt/crypto\";
class Seen { constructor(public n: number) {} }
function main() {
  const h = new Sha512();
  h.update([97, 98]);
  console.log(sha256Hex(\"ab\"), h.digest().length, hmacSha256([1], [2])[0]);
  try { console.log(new URL(\"http://a.b/c?d=1\").pathname, JSON.parse(\"{\\\"a\\\": 1}\")); }
  catch (e) { console.log(String(e)); }
  console.log(new Seen(3).n, \"x,y\".split(\",\").length, \"abc\".indexOf(\"c\"), [3, 1].sort());
}
";

/// A version as an object's table has it.
struct Line {
    asked: Vec<(Vec<u8>, Vec<u8>)>,
    told: Vec<Vec<u8>>,
    head: Vec<u8>,
    externs: Vec<crate::vir::ExternFn>,
}

#[derive(Default)]
struct Table(HashMap<Vec<u8>, Line>);

impl KeptFunctions for Table {
    fn start_pass(&self) {}

    fn find<'k>(
        &'k self,
        function: &[u8],
        ask: &mut dyn FnMut(&[u8]) -> Option<Vec<u8>>,
    ) -> Found<'k> {
        let Some(line) = self.0.get(function) else {
            return Found::Nothing;
        };
        if line.asked.iter().any(|(q, a)| ask(q).as_ref() != Some(a)) {
            return Found::Nothing;
        }
        Found::Version(KeptVersion {
            id: 0,
            told: line.told.iter().map(Vec::as_slice).collect(),
            head: &line.head,
            frame: None,
            statics: vec![],
            externs: line.externs.clone(),
            linked: true,
        })
    }

    fn unfit(&self, _: &PassEnd) -> Vec<crate::vir::FuncId> {
        vec![]
    }
}

/// The functions of std that the lowering `out` made, for a table: plain ones, by what they are
/// built for.
fn table(out: &KeptAndMade) -> Table {
    let text = |n: &u32| out.texts[*n as usize].clone();
    let lines = (out.made.iter())
        .filter(|m| m.symbol.starts_with("_V3std") && m.frame.is_empty())
        .map(|m| {
            let pairs = m.asked.iter().map(|p| &out.pairs[*p as usize]);
            let line = Line {
                asked: pairs.map(|(q, a)| (text(q), text(a))).collect(),
                told: m.told.iter().map(text).collect(),
                head: m.head.clone(),
                externs: m.externs.clone(),
            };
            (m.function.clone(), line)
        });
    Table(lines.collect())
}

/// `test` on `PROGRAM`, checked, and the options it is lowered with.
fn with<T>(test: impl FnOnce(&hir::Program, LowerOptions) -> T) -> T {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let std = manifest.join("../../std").canonicalize().unwrap();
    let (mut sm, mut diags) = (velt_common::SourceMap::new(), vec![]);
    let opts = velt_loader::LoadOptions {
        std_root: Some(std.clone()),
        root_source: Some(PROGRAM.to_string()),
        ..Default::default()
    };
    let root = manifest.join("src/tests/main.velt");
    let loaded = velt_loader::load_program(&mut sm, &root, opts, &mut diags).unwrap();
    let check = velt_sema::CheckOptions::default();
    let (p, diags) = velt_sema::check_with(&loaded.modules, loaded.root, check);
    let p = p.unwrap_or_else(|| panic!("check:\n{diags:#?}"));
    let opts = LowerOptions {
        source_map: Some(&sm),
        std_root: Some(&std),
        ..Default::default()
    };
    test(&p, opts)
}

/// `p` lowered with the functions `from`, and what that leaves.
fn lower(p: &hir::Program, opts: LowerOptions, from: Table) -> (Program, KeptAndMade) {
    let kept = Kept {
        from: Arc::new(from),
        out: Default::default(),
    };
    let opts = LowerOptions {
        kept: Some(&kept),
        ..opts
    };
    let program = lower_checked(p, &opts).unwrap();
    (program, kept.out.into_inner())
}

fn by_symbol(p: &Program) -> BTreeMap<&str, &Function> {
    p.funcs.iter().map(|f| (f.symbol.as_str(), f)).collect()
}

/// A program that takes std's functions from an object has a declaration for each, with the
/// signature it would lower, and lowers the others as it does without. What the object calls in it
/// is there, and given out.
#[test]
fn a_program_declares_the_functions_an_object_has() {
    with(|p, opts| {
        let plain = lower_checked(p, &opts).unwrap();
        let (_, made) = lower(p, opts, Table::default());
        assert!(made.taken.is_empty() && made.linked.is_empty());
        let (mut program, out) = lower(p, opts, table(&made));
        assert_eq!(out.taken.len(), out.linked.len());
        declare_linked(&mut program, &out.linked).unwrap();
        crate::verify(&program).unwrap();
        let (was, now) = (by_symbol(&plain), by_symbol(&program));
        let texts = [&plain, &program].map(|p| Canon::new(p, Mode::Link));
        for (symbol, f) in &now {
            let Some(own) = was.get(symbol) else {
                panic!("`{symbol}` is new");
            };
            assert_eq!((&own.params, own.ret), (&f.params, f.ret), "{symbol}");
            if f.linkage == Linkage::Import && own.linkage != Linkage::Import {
                assert!(out.linked.iter().any(|l| l == symbol), "{symbol}");
                continue;
            }
            assert_eq!(texts[0].text(own), texts[1].text(f), "{symbol}");
        }
        assert!(out.linked.len() > 100, "{} declared", out.linked.len());
        // Of each kind of signature.
        for name in ["N6Sha512M6update", "N8sha256Of", "M11constructor"] {
            let one = |s: &String| s.contains(name);
            assert!(
                out.linked.iter().any(one),
                "no `{name}` in {:#?}",
                out.linked
            );
        }
        // What a function the object defines calls is defined where the object can find it.
        let calls = |s: &str| {
            let f = plain.funcs.iter().find(|f| f.symbol == s).unwrap();
            crate::notes::FnNotes::of(f)
        };
        for symbol in &out.linked {
            for g in calls(symbol).functions() {
                let callee = &plain.funcs[g.0 as usize].symbol;
                let f = now.get(callee.as_str());
                let f = f.unwrap_or_else(|| panic!("`{symbol}` calls `{callee}`, which is gone"));
                assert!(f.linkage != Linkage::Internal, "`{callee}` is hidden");
            }
        }
    });
}

/// A function is lowered as ever where one answer differs, and where its signature is another.
#[test]
fn a_function_that_does_not_fit_is_lowered() {
    with(|p, opts| {
        let (_, made) = lower(p, opts, Table::default());
        let digest = made.made.iter().find(|m| m.symbol.contains("N8sha256Of"));
        let digest = digest.expect("sha256Of");
        let linked = |change: &dyn Fn(&mut Line)| {
            let mut from = table(&made);
            change(from.0.get_mut(&digest.function).unwrap());
            let (_, out) = lower(p, opts, from);
            out.linked.contains(&digest.symbol)
        };
        assert!(linked(&|_| ()));
        assert!(!linked(&|l| l.asked[0].1.push(0)));
        // Another function's: without the call site as its last parameter.
        let other = made
            .made
            .iter()
            .find(|m| m.symbol.contains("N10blockFault"));
        let other = other.expect("blockFault").head.clone();
        assert!(!linked(&|l| l.head.clone_from(&other)));
    });
}
