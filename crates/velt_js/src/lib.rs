//! A TypeScript or TSX module as JavaScript: the types taken off, the TSX written as its runtime
//! takes it. For modules that also run in a browser or in Node; which modules mean the same there
//! is `velt check --ts-compat`'s to say (docs/internals/design/tsx.md "Sharing components with
//! the client"), not this crate's.
//!
//! [`written`] works on the parsed module and its text. What JavaScript has too is copied as it
//! stands, and a type is replaced by white space, so what stays keeps its line and column. Only
//! TSX, enums and parameter properties are written anew; [`Map`] says where everything comes
//! from. An import that is only used as a type goes, whether it says `type` or not.
//!
//! What JavaScript has no form of (a `struct`, an `extend` block, `5u8`, a decorator) is an
//! error at its place.

mod cuts;
mod enums;
mod jsx;
mod map;
mod scan;
mod used;

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

pub use map::Map;

/// How a module is written.
#[derive(Clone, Copy)]
pub struct How<'a> {
    pub tsx: Tsx<'a>,
    /// The specifier written for one of the source: `"./parts"` may become
    /// `"/assets/parts-3f2a.js"`. The specifiers TSX adds are passed through it too.
    pub specifier: &'a dyn Fn(&str) -> String,
    /// For a text that is shipped: the tokens of the source as its parser read them
    /// (`velt_syntax::token_ranges_as`). Comments go, and white space stays only where two tokens
    /// need it or a line's end may end a statement; a text, a template, a regular expression and
    /// JSX text keep every character, and the [`Map`] says where each token comes from. `None`:
    /// what stays keeps its line and column.
    pub small: Option<&'a [std::ops::Range<u32>]>,
}

/// The form TSX is written in: what the browser half of a module's import source takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tsx<'a> {
    /// `jsx(tag, props, key)`, `jsxs` for several children and `Fragment`, imported from this
    /// module: TypeScript's `react-jsx`.
    Calls(&'a str),
    /// One shape for each place in the source, made once, and the values that fill it, from the
    /// `template`, `block`, `child`, `spread`, `model`, `style` and `attributes` of this module:
    ///
    /// - `template([tag, fixed, live, children], kinds)`: `fixed` are the attributes that never
    ///   change, `live` the others as `[name, value's number]`, a child is a text, another such
    ///   list or a value's number, and the tag of a fragment is `""`. `kinds` says of each value
    ///   what it is: 0 anything, 1 a text, 2 an attribute, 3 a handler (`on…`), 4 `model`, 5 a `style`,
    ///   6 a spread. What does the last three is given by its kind to a template that has one:
    ///   `template(…, kinds, { 4: model, 5: style, 6: attributes })`.
    /// - `block(shape, values, key)` is an element; `shape.still` one without values or key.
    /// - `child(component, props, key)`; `{...x}` among its props is `...spread(x)`.
    ///
    /// An element with `{...x}` has one value, its first, named `"..."`, for all its attributes but `key`
    /// and `model`, its handlers too: an object in the order of the source, `{ "title": "a", ...spread(x) }`.
    ///
    /// Not settled yet: a runtime that takes this form is being written.
    Shapes(&'a str),
}

/// A module as JavaScript.
#[derive(Clone, Debug)]
pub struct Written {
    pub text: String,
    pub map: Map,
    /// What it still imports, and exports of other modules.
    pub imports: Vec<Imported>,
}

/// An import that JavaScript keeps, `import("…")` too, or an `export … from`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imported {
    pub from: String,
    /// Where that stands.
    pub span: Span,
    /// The names it takes, as the other module exports them, each with its place. None for the whole
    /// module (`import "./a"`, `import * as a`, `export * from`).
    pub names: Vec<(String, Span)>,
}

/// `module`, parsed from `source` (with `ParseOptions::for_js`, so that `import()`, `10n` and class
/// expressions are read), as JavaScript.
pub fn written(module: &ast::Module, source: &str, how: &How) -> Result<Written, Vec<Diagnostic>> {
    let cuts = cuts::of(module, source)?;
    let out = jsx::Writer::new(source, &cuts, how).module(module)?;
    let out = if how.small.is_some() {
        out.closed()
    } else {
        out
    };
    Ok(Written {
        text: out.text,
        map: Map { places: out.places },
        imports: cuts.imports,
    })
}
