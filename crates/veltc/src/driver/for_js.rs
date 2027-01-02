//! The load of `velt build --js`: the modules a page's first file reaches, read to be written as
//! JavaScript ([`loader::LoadOptions::for_js`]). Nothing of them is type-checked here.

use super::{load_options, loader, on_pipeline_thread, stamp};
use super::{BuildError, BuildOptions, CheckScope, Session};

pub fn load_for_js(sess: &mut Session, opts: &BuildOptions) -> Result<loader::Loaded, BuildError> {
    on_pipeline_thread(sess, |sess| {
        stamp::check_fetched(opts).map_err(BuildError::Failed)?;
        let scope = CheckScope::default();
        let load = loader::LoadOptions {
            for_js: true,
            check_variants: false,
            ..load_options(false, opts, &scope)
        };
        loader::load_program(&mut sess.sm, &opts.input, load, &mut sess.diagnostics)
            .map_err(BuildError::Failed)
    })
}
