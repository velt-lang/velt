//! What the rounds of generating and checking a program (`rounds`) hold between them.

use velt_common::FileId;
use velt_sema::generated::GenInput;
use velt_sema::SourceModule;

use super::cache;
use super::Described;
use crate::driver::KeptHandover;

/// The state of [`rounds`]: what was generated so far.
#[derive(Default)]
pub(super) struct Rounds {
    pub input: GenInput,
    /// The generated modules, parsed (what `input` holds the paths of): those checked as they
    /// are, and those a check rewrites first, checked as program modules (`needs_rewrite`).
    pub sources: Vec<SourceModule>,
    pub rewritten: Vec<SourceModule>,
    /// Those of this round, without their syntax trees, which the check has: what a generator
    /// wrote for a large program is as large as the program, and few programs need another round.
    /// [`Rounds::parse_again`] puts them in `sources`.
    pub unparsed: Vec<SourceModule>,
    /// How many times the generators ran (each run's modules are paths of their own).
    pub batches: u32,
    /// Per generated file: what it holds and the call that needed it, for errors in it.
    pub files: Vec<(FileId, Vec<Described>)>,
    /// What to offer the next build.
    pub offer: cache::Offer,
    /// The kept check of the round that gave the program, with what that round was given, when the
    /// session asked for one (`Session::kept`).
    pub pending: Option<KeptHandover>,
}

impl Rounds {
    /// Before a check: the modules generated since the last one began, for this one.
    pub fn parse_again(&mut self) {
        for mut m in std::mem::take(&mut self.unparsed) {
            let text = self.offer.files.iter().find(|f| f.path == m.path);
            let text = text.unwrap_or_else(|| unreachable!("ICE: no text of `{}`", m.path));
            // It parsed without errors when it was generated.
            m.ast = velt_syntax::parse_file(m.file, &text.text).0.into();
            self.sources.push(m);
        }
    }
}

pub(super) fn copy_module(m: &SourceModule) -> SourceModule {
    SourceModule {
        ast: m.ast.clone(),
        ..without_ast(m)
    }
}

/// [`copy_module`], with an empty syntax tree.
pub(super) fn without_ast(m: &SourceModule) -> SourceModule {
    SourceModule {
        path: m.path.clone(),
        is_std: m.is_std,
        file: m.file,
        ast: std::sync::Arc::new(velt_syntax::ast::Module {
            items: vec![],
            span: m.ast.span,
            jsx_import_source: None,
            fn_names: vec![],
            typescript: false,
            value_catches: vec![],
        }),
        imports: m.imports.clone(),
        jsx_runtime: m.jsx_runtime.clone(),
        lazy_bodies: m.lazy_bodies.clone(),
        package: m.package.clone(),
        worker_class: m.worker_class,
        extra: m.extra,
    }
}
