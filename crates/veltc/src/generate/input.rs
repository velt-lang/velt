//! What the generator host reads from its standard input (std/generate/input.velt `Input`): the
//! marker of its records, the names' prefix, the types of the model, the generated functions and the
//! requests. A row of fields without names, in the order both sides know: a number is its digits and
//! a newline; a text is the number of its bytes, then the bytes; a list is the number of its items,
//! then the items. The host and the compiler are of one toolchain, and a host is built again when
//! std or the compiler changed, so the form has no version.

use std::fmt::Write;

use velt_sema::generated::model::Model;

/// The fields written so far.
#[derive(Default)]
pub(super) struct Fields(String);

impl Fields {
    fn num(&mut self, n: impl Into<i64>) {
        let _ = writeln!(self.0, "{}", n.into());
    }

    /// An index the model may leave out.
    fn index(&mut self, i: Option<u32>) {
        self.num(i.map_or(-1, i64::from));
    }

    pub fn count(&mut self, n: usize) {
        let _ = writeln!(self.0, "{n}");
    }

    pub fn text(&mut self, s: &str) {
        self.count(s.len());
        self.0.push_str(s);
    }

    pub fn nums(&mut self, all: &[u32]) {
        self.count(all.len());
        all.iter().for_each(|n| self.num(*n));
    }

    pub fn texts<'a>(&mut self, all: impl ExactSizeIterator<Item = &'a str>) {
        self.count(all.len());
        all.for_each(|s| self.text(s));
    }

    /// Std's `readType` (std/generate/serve.velt) for each type.
    pub fn model(&mut self, m: &Model) {
        self.count(m.types.len());
        for t in &m.types {
            for s in [t.kind, &t.display, &t.qualified_name, &t.spelling, &t.repr] {
                self.text(s);
            }
            for all in [&t.args, &t.arms, &t.arm_order, &t.key_order] {
                self.nums(all);
            }
            self.num(t.per_object);
            self.index(t.base);
            self.nums(&t.subclasses);
            self.nums(&t.generic_subclasses);
            self.text(&t.literal);
            self.num(t.may_be_proxy);
            self.num(t.keeps_keys);
            self.num(t.has_properties);
            self.num(t.class_value);
            self.num(t.dynamic);
            self.text(&t.private_field);
            self.text(t.ctor_access);
            self.texts(t.factories.iter().map(String::as_str));
            self.index(t.at);
            self.count(t.fields.len());
            for f in &t.fields {
                self.text(&f.name);
                self.num(f.ty);
                self.num(f.optional);
                self.num(f.readonly);
                self.num(f.private);
                self.num(f.es_private);
                self.num(f.has_default);
                self.num(f.getter);
                self.num(f.std_private);
                self.index(f.via);
                self.num(f.at);
            }
            self.count(t.members.len());
            for m in &t.members {
                self.text(&m.name);
                self.text(&m.value);
            }
            self.count(t.methods.len());
            for m in &t.methods {
                self.text(&m.name);
                self.num(m.params);
                self.num(m.ret);
            }
        }
    }

    /// The input as the output cache's key knows it: without the marker, which is new for each run.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// What the host reads: `marker` first.
    pub fn marked(&self, marker: &str) -> String {
        format!("{}\n{marker}{}", marker.len(), self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::Fields;

    #[test]
    fn fields_say_their_length_in_bytes() {
        let mut f = Fields::default();
        f.text("");
        f.text("a\nå\u{1f600}");
        f.nums(&[]);
        f.nums(&[7, 0]);
        f.texts(["x", ""].into_iter());
        f.index(None);
        f.num(true);
        assert_eq!(
            f.as_str(),
            "0\n8\na\nå\u{1f600}0\n2\n7\n0\n2\n1\nx0\n-1\n1\n"
        );
        assert_eq!(f.marked("m1"), format!("2\nm1{}", f.as_str()));
    }
}
