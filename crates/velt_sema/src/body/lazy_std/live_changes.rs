//! What of [`Assumed`] a body is checked otherwise for: a package's bodies in std's unit, checked
//! before there was a program, are not this program's then (`crate::units::fit`).

use super::Assumed;

impl Assumed {
    /// What of it a body is checked otherwise for, wherever it is written, the first there is: a
    /// unit checked without it has bodies that aren't this program's. Every field is sorted here,
    /// so that a new one is asked which it is.
    pub(crate) fn changes_bodies(&self) -> Option<&'static str> {
        let Assumed {
            frozen,
            record_views,
            record_lost,
            records_built,
            // Comes with `records_built`: which casts stop where the others are built.
            record_stopped: _,
            left_out,
            made_ifaces,
            // How `made_ifaces` was found.
            made_rounds: _,
            // When `no_fills` was found.
            fills_late: _,
            made_off,
            static_tables,
            kept_literals,
            field_types,
            literal_unions,
            strict_catches,
            no_fn_keeps,
            views,
            view_extends,
            lists_any,
            assigns_given,
            // Come with `view_extends`.
            added_classes: _,
            view_tests,
            no_views,
            literal_views,
            no_fills,
            deleted,
            widened,
            record_refusals,
            // Which std the program has, asked of the program that is built.
            constructs: _,
            defs: _,
            record_conversion: _,
            tasks: _,
            jobs: _,
            module_state: _,
            promises: _,
            host_text: _,
            hooks: _,
            own: _,
        } = self;
        let all = [
            (!frozen.is_empty(), "freezes a type"),
            (!record_views.is_empty(), "sees an object as a record"),
            (!record_lost.is_empty(), "writes to a copy of a record"),
            (*records_built, "builds an object of a record's entries"),
            (!left_out.is_none(), "leaves out a spread's field"),
            (!made_ifaces.is_empty(), "makes an interface's value"),
            (*made_off, "makes interfaces' values"),
            (!kept_literals.is_none(), "keeps literal types"),
            (!field_types.is_none(), "has fields without a written type"),
            (!literal_unions.is_empty(), "returns object literals"),
            (*strict_catches, "reads `catch`es by the strict rule"),
            (*no_fn_keeps, "keeps no constant for a function"),
            (*views || *view_extends, "sees objects as other types"),
            (
                *lists_any,
                "lists the keys given to an object without fields",
            ),
            (
                !assigns_given.is_empty(),
                "assigns from an object that was given keys",
            ),
            (!view_tests.is_empty(), "tests writes through other types"),
            (
                !static_tables.is_empty(),
                "reaches a class's static members through an `any`",
            ),
            (*no_views, "can't see objects as other types"),
            (*literal_views, "has a literal with accessors as data"),
            (*no_fills, "would lose a write to a copy"),
            (!deleted.is_empty(), "deletes a property"),
            (
                !widened.is_empty(),
                "gives a property room for another value",
            ),
            (*record_refusals, "has records that refuse a write"),
        ];
        all.iter().find(|(is, _)| *is).map(|(_, what)| *what)
    }
}
