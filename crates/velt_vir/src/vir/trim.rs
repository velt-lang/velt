//! The room a function's lists have beyond what they hold.

use super::Function;

impl Function {
    /// Gives back the room its lists grew beyond what they hold. Lowering adds to them one
    /// statement at a time, and most blocks have one or two where a list starts with room for
    /// four, while a program's functions are all held until they are compiled.
    pub fn trim(&mut self) {
        self.locals.shrink_to_fit();
        self.blocks.shrink_to_fit();
        for b in &mut self.blocks {
            b.stmts.shrink_to_fit();
        }
        self.locs.shrink_to_fit();
        for l in &mut self.locs {
            l.shrink_to_fit();
        }
    }
}
