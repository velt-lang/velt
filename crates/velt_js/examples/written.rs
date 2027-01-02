//! A module as JavaScript: `written [--shapes] [--small] <module TSX is from> <file>…`.
use velt_js::{written, How, Tsx};
fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let shapes = args[0] == "--shapes";
    if shapes {
        args.remove(0);
    }
    let small = args[0] == "--small";
    if small {
        args.remove(0);
    }
    let from = args.remove(0);
    let how = How {
        tsx: if shapes {
            Tsx::Shapes(&from)
        } else {
            Tsx::Calls(&from)
        },
        specifier: &|s| s.to_string(),
        small: None,
    };
    for f in args {
        let src = std::fs::read_to_string(&f).expect("a file");
        let mut sm = velt_common::SourceMap::new();
        let id = sm.add(f.clone(), src.clone());
        let options = velt_syntax::ParseOptions {
            plain_ts: f.ends_with(".ts"),
            for_js: true,
            ..Default::default()
        };
        let parsed = velt_syntax::parse_with(id, &src, &options);
        let tokens = velt_syntax::token_ranges_as(&src, &options);
        let how = How {
            small: small.then_some(&tokens),
            ..how
        };
        let errors = parsed.diags.iter().filter(|d| d.is_error());
        let diags: Vec<_> = errors.cloned().collect();
        let out = if diags.is_empty() {
            written(&parsed.module, &src, &how)
        } else {
            Err(diags)
        };
        match out {
            Ok(w) => print!("{}", w.text),
            Err(ds) => {
                ds.iter().for_each(|d| eprint!("{}", d.render(&sm)));
                std::process::exit(1);
            }
        }
    }
}
