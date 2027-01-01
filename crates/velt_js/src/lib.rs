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

use velt_common::Diagnostic;
use velt_syntax::ast;

pub use map::Map;

/// How a module is written.
#[derive(Clone, Copy)]
pub struct How<'a> {
    pub tsx: Tsx<'a>,
    /// The specifier written for one of the source: `"./parts"` may become
    /// `"/assets/parts-3f2a.js"`. The specifiers TSX adds are passed through it too.
    pub specifier: &'a dyn Fn(&str) -> String,
}

/// The form TSX is written in: what the browser half of a module's import source takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tsx<'a> {
    /// `jsx(tag, props, key)`, `jsxs` for several children and `Fragment`, imported from this
    /// module: TypeScript's `react-jsx`.
    Calls(&'a str),
    /// One shape for each place in the source, made once, and the values that fill it, from the
    /// `template`, `block` and `child` of this module:
    ///
    /// - `template([tag, fixed, live, children], kinds)`: `fixed` are the attributes that never
    ///   change, `live` the others as `[name, value's number]`, a child is a text, another such
    ///   list or a value's number, and the tag of a fragment is `""`. `kinds` says of each value
    ///   what it is: 0 anything, 1 a text, 2 an attribute, 3 a handler (`on…`), 4 `model`.
    /// - `block(shape, values, key)` is an element; `shape.still` one without values or key.
    /// - `child(component, props, key)`.
    ///
    /// Not settled yet: a runtime that takes this form is being written.
    Shapes(&'a str),
}

/// A module as JavaScript.
#[derive(Clone, Debug)]
pub struct Written {
    pub text: String,
    pub map: Map,
}

/// `module`, parsed from `source` (with `ParseOptions::for_js`, so that `import()`, `10n` and class
/// expressions are read), as JavaScript.
pub fn written(module: &ast::Module, source: &str, how: &How) -> Result<Written, Vec<Diagnostic>> {
    let cuts = cuts::of(module, source)?;
    let out = jsx::Writer::new(source, &cuts, how).module(module)?;
    Ok(Written {
        text: out.text,
        map: Map { places: out.places },
    })
}
