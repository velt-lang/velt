//! `VELT_KEPT_COMPARE=<directory>`: each debug build writes a file there with a row for every
//! function it compiled: the hash of each part of what its code depends on ([`super::key`]), then
//! those of what was made of it (`velt_codegen_cl::Finished`). Nothing is reused. Two rows of any
//! builds that agree in every part and not in what was made show that a part is missing
//! (`scripts/kept-compare.py` reads the files, and counts for each part the functions it alone
//! tells apart).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Mutex;

use velt_codegen_cl::{Finished, Refs};
use velt_opt::DebugPlan;
use velt_vir::fingerprint::{Canon, Mode, Names};
use velt_vir::vir::{FuncId, Function, Program};

use super::key::{Parts, PARTS};
use super::lock;

/// The rows of one build.
pub(super) struct Compare {
    dir: PathBuf,
    build: String,
    names: Names,
    /// A function's parts until it is compiled, then its whole row.
    rows: Mutex<BTreeMap<u32, (String, Refs)>>,
}

impl Compare {
    /// `None` unless the build was asked to.
    pub fn wanted(program: &Program, build: &dyn Fn() -> String) -> Option<Compare> {
        let dir = std::env::var_os("VELT_KEPT_COMPARE").filter(|v| !v.is_empty())?;
        Some(Compare::new(program, build(), dir.into()))
    }

    pub fn new(program: &Program, build: String, dir: PathBuf) -> Compare {
        Compare {
            dir,
            build,
            names: Canon::new(program, Mode::Link).into_names(),
            rows: Mutex::default(),
        }
    }

    /// Each function's row: its name, its parts and what was made, a space between each two.
    pub fn rows(&self) -> Vec<String> {
        lock(&self.rows)
            .values()
            .map(|(row, _)| row.clone())
            .collect()
    }

    /// `func` as the passes get it.
    pub fn before(&self, program: &Program, id: FuncId, func: &Function, plan: &DebugPlan) {
        let canon = Canon::with(program, Mode::Link, &self.names);
        let asked = plan.asked(id, func);
        let mut makes = asked.makes.clone();
        makes.sort_by(|a, b| program.func(*a).symbol.cmp(&program.func(*b).symbol));
        let refs = Refs::of(id, func, &makes);
        let parts = Parts::of(&self.build, program, &canon, func, &asked, &refs);
        let mut row = func.symbol.clone();
        parts.0.iter().for_each(|p| hash(&mut row, p.as_bytes()));
        lock(&self.rows).insert(id.0, (row, refs));
    }

    /// The function is compiled: what would be stored of it, which has to make it again.
    pub fn finished(&self, made: &Finished<'_>) {
        if let Some((row, refs)) = lock(&self.rows).get_mut(&made.id().0) {
            let stored = made.stored(refs);
            let bytes = stored.and_then(|s| s.to_bytes().ok_or("it has no bytes".into()));
            match bytes {
                Ok(bytes) if made.is(&bytes, refs) => hash(row, &bytes),
                Ok(_) => row.push_str(" another-function"),
                Err(why) => {
                    let _ = write!(row, " {}", why.replace(' ', "-"));
                }
            }
        }
    }

    /// Write the rows. A check that can't leave its result is no check, so this is an error.
    pub fn write(&self) -> Result<(), String> {
        let mut out = format!("symbol {} | made\n", PARTS.join(" "));
        for row in self.rows() {
            out.push_str(&row);
            out.push('\n');
        }
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let name = format!(
            "{}-{}.rows",
            std::process::id(),
            time.unwrap_or_default().as_nanos()
        );
        std::fs::create_dir_all(&self.dir)
            .and_then(|()| std::fs::write(self.dir.join(name), out))
            .map_err(|e| format!("VELT_KEPT_COMPARE: {}: {e}", self.dir.display()))
    }
}

fn hash(row: &mut String, bytes: &[u8]) {
    let mut h = velt_build_cache::KeyHasher::new();
    h.part(bytes);
    let _ = write!(row, " ");
    h.finish().0.iter().take(8).for_each(|b| {
        let _ = write!(row, "{b:02x}");
    });
}
