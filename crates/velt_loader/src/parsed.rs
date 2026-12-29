//! The program's own files, as a load that is thrown away parsed them, for the load of the same program
//! after it (veltc `driver::units_lowering`): the two read std another way, and nothing of the program.
//!
//! A module's syntax has the number of its file in each span. So it serves the next load only where that
//! gives the file the same number, which it does as long as it loads the same files in the same order; else
//! the file is parsed again. A file whose parse gave more than the module, a diagnostic or an ambient
//! declaration, is parsed again too.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use velt_common::{FileId, SourceFile, SourceMap};
use velt_syntax::ast;

use crate::Loaded;

/// What a load keeps for the one after it ([`Loaded::parsed`], [`crate::LoadOptions::parsed`]).
#[derive(Default)]
pub struct ParsedFiles(HashMap<PathBuf, Parsed>);

struct Parsed {
    file: SourceFile,
    id: FileId,
    /// `None`: its parse gave more than the module.
    ast: Option<Arc<ast::Module>>,
}

impl Loaded {
    /// The program's own files, whose texts `sm` has. The load is over: it has no modules after this.
    pub fn parsed(&mut self, sm: &SourceMap) -> ParsedFiles {
        let alone = &self.state.parsed_alone;
        let own = (std::mem::take(&mut self.modules).into_iter()).filter(|m| !m.is_std);
        let parsed = own.map(|m| {
            let (id, file) = (m.file, sm.get(m.file).copy());
            let ast = alone.contains(&id).then_some(m.ast);
            (file.path.clone(), Parsed { file, id, ast })
        });
        ParsedFiles(parsed.collect())
    }
}

impl ParsedFiles {
    /// Did the load before parse the file `path`?
    pub(crate) fn has(&self, path: &Path) -> bool {
        self.0.contains_key(path)
    }

    /// Adds the file `path` with the text `src` to `sm` as the load before had it: with its syntax where the
    /// file has the number it had. `None`: that load didn't have it so.
    pub(crate) fn add(
        &mut self,
        sm: &mut SourceMap,
        path: &Path,
        src: &str,
    ) -> Option<(FileId, Option<Arc<ast::Module>>)> {
        let parsed = self.0.remove(path)?;
        if !parsed.file.is_written(src) {
            return None;
        }
        let id = sm.add_file(&parsed.file);
        Some((id, parsed.ast.filter(|_| id == parsed.id)))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use velt_common::SourceMap;

    use super::ParsedFiles;
    use crate::{load_program, LoadOptions, Loaded};

    struct Program {
        dir: tempfile::TempDir,
        sm: SourceMap,
    }

    /// A program of `files`, whose first is its root, over a std of one module.
    fn program(files: &[(&str, &str)]) -> Program {
        let dir = tempfile::tempdir().unwrap();
        let write = |at: &Path, text: &str| {
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        };
        write(
            &dir.path().join("std/prelude/index.velt"),
            "export function p(): i64 { return 0; }\n",
        );
        for (file, text) in files {
            write(&dir.path().join("src").join(file), text);
        }
        let sm = SourceMap::default();
        Program { dir, sm }
    }

    impl Program {
        /// The program loaded over the files `sm` has, with what `parsed` has.
        fn load(&mut self, parsed: ParsedFiles, stop_above: Option<usize>) -> (Loaded, usize) {
            self.load_with(parsed, stop_above, &[])
        }

        /// [`Self::load`] with the further roots `extra`.
        fn load_with(
            &mut self,
            parsed: ParsedFiles,
            stop_above: Option<usize>,
            extra: &[&str],
        ) -> (Loaded, usize) {
            let src = self.dir.path().join("src");
            let extra: Vec<_> = extra.iter().map(|f| src.join(f)).collect();
            let opts = LoadOptions {
                extra_roots: &extra,
                std_root: Some(self.dir.path().join("std")),
                parsed: parsed.into(),
                stop_above,
                ..Default::default()
            };
            let mut diags = vec![];
            let root = self.dir.path().join("src/main.velt");
            let loaded = load_program(&mut self.sm, &root, opts, &mut diags).unwrap();
            (loaded, diags.len())
        }

        /// What `loaded` parsed, and the files of `sm` from `keep` on gone.
        fn again(&mut self, mut loaded: Loaded, keep: usize) -> ParsedFiles {
            let parsed = loaded.parsed(&self.sm);
            self.sm.truncate(keep);
            parsed
        }
    }

    const FILES: [(&str, &str); 3] = [
        (
            "main.velt",
            "import { a } from \"./a\";\nconsole.log(a());\n",
        ),
        (
            "a.velt",
            "import { b } from \"./b\";\nexport function a(): i64 { return b(); }\n",
        ),
        ("b.velt", "export function b(): i64 { return 1; }\n"),
    ];

    /// Each module's path, file and syntax.
    fn modules(loaded: &Loaded) -> Vec<String> {
        let of = |m: &velt_sema::SourceModule| format!("{} {:?} {:?}", m.path, m.file, m.ast);
        loaded.modules.iter().map(of).collect()
    }

    #[test]
    fn the_load_after_one_thrown_away_parses_no_file_of_the_program() {
        let mut p = program(&FILES);
        let (first, _) = p.load(Default::default(), None);
        assert_eq!(first.state.parses, 3);
        let as_first = modules(&first);
        let parsed = p.again(first, 0);
        let (second, _) = p.load(parsed, None);
        assert_eq!(second.state.parses, 0);
        assert_eq!(modules(&second), as_first);
        // And a third after that one.
        let parsed = p.again(second, 0);
        assert_eq!(p.load(parsed, None).0.state.parses, 0);
    }

    /// Its spans would be another file's.
    #[test]
    fn a_file_that_gets_another_number_is_parsed_again() {
        let mut p = program(&FILES);
        let (first, _) = p.load(Default::default(), None);
        let parsed = p.again(first, 0);
        p.sm.add("before.velt", "");
        let (second, _) = p.load(parsed, None);
        assert_eq!(second.state.parses, 3);
        let mut fresh = program(&FILES);
        fresh.sm.add("before.velt", "");
        let (whole, _) = fresh.load(Default::default(), None);
        assert_eq!(modules(&second), modules(&whole));
    }

    #[test]
    fn an_edited_file_and_one_with_more_than_its_module_are_parsed_again() {
        let mut p = program(&FILES);
        let (first, _) = p.load(Default::default(), None);
        let parsed = p.again(first, 0);
        let edited = "export function b(): i64 { return 22; }\n";
        std::fs::write(p.dir.path().join("src/b.velt"), edited).unwrap();
        let (second, _) = p.load(parsed, None);
        assert_eq!(second.state.parses, 1);
        assert!(p.sm.files().any(|(_, f)| f.text() == edited));
        // A syntax error is reported by each load, and so is an ambient constant without a value.
        for more in ["let = ;\n", "declare const N: number;\nconsole.log(N);\n"] {
            let main = format!("import {{ b }} from \"./b\";\n{more}");
            let mut p = program(&[("main.velt", &main), FILES[2]]);
            let (first, said) = p.load(Default::default(), None);
            assert!(said > 0, "{more}");
            let parsed = p.again(first, 0);
            let (second, again) = p.load(parsed, None);
            assert_eq!((second.state.parses, again), (1, said), "{more}");
        }
    }

    #[test]
    fn a_load_ends_once_it_has_so_much_of_the_program() {
        let mut p = program(&FILES);
        let size = |n: usize| FILES[..n].iter().map(|f| f.1.len()).sum::<usize>();
        assert!(!p.load(Default::default(), Some(size(3))).0.stopped);
        p.sm.truncate(0);
        let (first, _) = p.load(Default::default(), Some(size(1)));
        assert!(first.stopped);
        assert_eq!(
            first.state.parses, 2,
            "main.velt is not over the limit, a.velt is"
        );
        let parsed = p.again(first, 0);
        let (second, _) = p.load(parsed, None);
        assert!(!second.stopped);
        assert_eq!(second.state.parses, 1);
        assert_eq!(second.modules.iter().filter(|m| !m.is_std).count(), 3);
    }

    /// Also where one of the further roots is what brings it over.
    #[test]
    fn a_load_ends_in_a_further_root_too() {
        let files = [("main.velt", "console.log(1);\n"), FILES[1], FILES[2]];
        let mut p = program(&files);
        let above = |n: usize| Some(files[..n].iter().map(|f| f.1.len()).sum::<usize>());
        let (first, _) = p.load_with(Default::default(), above(1), &["a.velt"]);
        assert!(first.stopped, "b.velt, which a.velt imports, isn't loaded");
        assert_eq!(first.modules.iter().filter(|m| !m.is_std).count(), 2);
        p.sm.truncate(0);
        let (whole, _) = p.load_with(Default::default(), above(3), &["a.velt"]);
        assert!(!whole.stopped);
        assert_eq!(whole.modules.iter().filter(|m| !m.is_std).count(), 3);
    }
}
