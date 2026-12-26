//! The answers of the whole program's code that functions were lowered with: whether some code writes a
//! field, which params reach a function value. An edit that is the first to call `Math.max` adds what
//! std's code of it does, and so another sum of all code; what a function was told of one field
//! hardly ever changes with it. So each answer is kept with who read it (`Cx::readers`), and a
//! reload whose sum is another asks them all again and lowers the readers of those that differ.

use super::super::Cx;
use super::About;

impl Cx<'_> {
    /// The function being built was given the answer `now` to `about`.
    pub(in crate::lower) fn note_answer(&mut self, about: About, now: u64) {
        if self.glue_slots.keep_all {
            self.note_reader(about);
            self.answers.insert(about, now);
        }
    }

    /// The answers given that the code at hand gives otherwise.
    pub(super) fn changed_answers(&mut self) -> Vec<About> {
        let mut answers = std::mem::take(&mut self.answers);
        let mut changed = vec![];
        for (&about, was) in &mut answers {
            let now = match about {
                About::Written(t, i, moves) => self.find_field_written(t, i, moves).into(),
                About::Loose(t, i) => self.find_loose_written(t, i).into(),
                About::Late(t, i) => self.find_written_late(t, i).into(),
                About::Params(d, args) => self.find_value_param_bits(d, args),
                About::Stores(_) | About::Writes(..) | About::Body(_) => continue,
            };
            if now != *was {
                *was = now;
                changed.push(about);
            }
        }
        self.answers = answers;
        changed
    }
}
