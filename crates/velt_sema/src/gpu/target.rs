//! What a printer is: one language of graphics cards, writing the checked form ([`super::ir`]).

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::ir::{Buffer, Const, ConstId, Func, Item, Program, Struct, StructId};

/// Printed lines, each with where it stands in Velt.
#[derive(Clone, Debug, Default)]
pub(crate) struct Text {
    pub text: String,
    pub lines: Vec<Span>,
}

impl Text {
    pub(crate) fn line(&mut self, depth: usize, line: &str, span: Span) {
        self.text.extend(std::iter::repeat_n("  ", depth));
        self.text.push_str(line);
        self.text.push('\n');
        self.lines.push(span);
    }
}

/// What things outside a function are called in the text ([`super::names`]).
pub(crate) trait Names {
    fn item(&self, i: Item) -> String;
    fn buffer(&self, b: Buffer) -> String;
    /// The number of elements of the table `c`.
    fn table(&self, c: ConstId) -> Option<usize>;
    /// The field at place `k` of `s`.
    fn field(&self, s: StructId, k: u32) -> String;
}

/// A language the checked form is printed in.
pub(crate) trait Target {
    /// Can't a variable be called `name`: a word of the language, or something it has that a
    /// printed function may use?
    fn reserved(&self, name: &str) -> bool;
    /// The struct, whose fields are called `fields`.
    fn structure(&self, s: &Struct, name: &str, fields: &[String], names: &dyn Names) -> Text;
    /// What a type needs to lie in memory as its numbers: `i` is one of [`Item::Memory`],
    /// [`Item::Load`] and [`Item::Store`].
    fn memory(&self, i: Item, program: &Program, names: &dyn Names) -> Text;
    fn constant(&self, c: &Const, name: &str, names: &dyn Names) -> Text;
    /// The function, whose variables are called `vars`; a parameter that is assigned has the name
    /// of [`super::names::param_symbol`] in its head. `atomic`: `ir::Program::atomic`.
    fn function(
        &self,
        f: &Func,
        name: &str,
        vars: &[String],
        names: &dyn Names,
        atomic: &FxHashSet<Buffer>,
    ) -> Text;
}
