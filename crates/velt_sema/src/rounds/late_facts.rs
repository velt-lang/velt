//! What a check learns only once its bodies are checked, asked for of one more round.

use super::*;

/// Why there is another round: [`late_facts`].
pub(super) struct Late {
    pub why: &'static str,
    /// The round may accept what this one refused.
    pub mends: bool,
}

/// Is each of [`late_facts`] to get a round of its own (`VELT_LATE_ALONE=1`)? For the test that the
/// program comes out the same (veltc's tests/late_facts.rs).
fn alone() -> bool {
    std::env::var_os("VELT_LATE_ALONE").is_some_and(|v| v == "1")
}

/// What a round whose sets are settled found that the next is to assume, all of it at once, as
/// each round after the sets are settled runs every pass: why there is another round, the first of
/// them. `views_found`: views of objects were found (`Ctx::views_changed`);
/// `deleted`: names of properties that may be deleted (`Ctx::deleted_grown`), or that
/// interfaces' objects may get keys no type of theirs has (`crate::extra_keys::named`); `statics`:
/// classes an `any` can reach (`crate::static_tables`).
///
/// Each only adds to what is assumed, and none takes away what another found: the round after them
/// has found all of it, in whatever order ([`alone`]).
pub(super) fn late_facts(
    cx: &mut Ctx,
    (views_found, deleted, statics): (ViewsFound, bool, bool),
    a: &mut Assumed,
) -> Option<Late> {
    let no_errors = error_count(cx) == 0;
    let object_views = views_found != ViewsFound::Assumed;
    let mut late: Option<Late> = None;
    for fact in Fact::ALL {
        let (why, mends) = fact.round();
        if late.is_some() && alone() {
            break;
        }
        let found = match fact {
            Fact::Frozen => crate::freezable::grown(cx, &mut a.frozen),
            Fact::Records => crate::object_copies::record_views::grown(cx, &mut a.record_views),
            Fact::LeftOut => no_errors && left_out::grown(cx, &mut a.left_out),
            Fact::Copies => no_errors && late.is_none() && cx.build_records(a),
            Fact::Views => {
                if object_views && late.is_none() {
                    late_views_round(views_found);
                }
                object_views
            }
            Fact::Lost => no_errors && late.is_none() && cx.lost_record_writes(&mut a.record_lost),
            // They still would after the others: more types that may be frozen make fewer views,
            // and records' views are of no object types.
            Fact::Deleted => deleted,
            Fact::Fills => !object_views && cx.fills_stopped(a),
            Fact::Statics => statics,
            Fact::Made => never_made_grown(cx, a),
            Fact::Returned => body::literal_unions::grown(cx, &mut a.literal_unions),
            Fact::Refusals => no_errors && cx.record_views_late(a),
            Fact::Code => no_errors && body::lazy_std::too_late(cx, a),
        };
        if found {
            let mended = late.as_ref().is_some_and(|l| l.mends);
            let why = late.map_or(why, |l| l.why);
            let mends = mended || mends;
            late = Some(Late { why, mends });
        }
    }
    late
}

/// What [`late_facts`] asks for.
#[derive(Clone, Copy)]
enum Fact {
    /// Types whose values may be frozen at run time, known once every body was checked
    /// (`crate::freezable`): their writes are checked against the mark.
    Frozen,
    /// Records passed as records of a wider value type, whose copy a write or an identity test may
    /// tell from them: views of them from the next round on.
    Records,
    /// Object literals that lost a field of a spread, which the program could see.
    LeftOut,
    /// Copies of records, known once views and writes are: asked where nothing before was found.
    Copies,
    /// Views of objects turned on once the bodies were checked.
    Views,
    /// Writes to a copy of a record, which stop from the next round on; as [`Fact::Copies`].
    Lost,
    /// Properties that may be deleted, by name (`crate::deleted_props`), or added.
    Deleted,
    /// Conversions of an object with more fields, which can't be views and would lose a write as
    /// copies: they stop, without the member slots only they needed.
    Fills,
    /// The classes an `any` can reach, whose objects are to answer for their static members.
    Statics,
    /// An interface an `in` took as never made was made (`crate::never_made`).
    Made,
    /// A union a field was refused in is one a function was found to return later.
    Returned,
    /// A record may be a view of an object after all, whose refusals weren't counted.
    Refusals,
    /// Code of std the program was found to need (`body::lazy_std::too_late`).
    Code,
}

impl Fact {
    const ALL: [Fact; 13] = [
        Fact::Frozen,
        Fact::Records,
        Fact::LeftOut,
        Fact::Copies,
        Fact::Views,
        Fact::Lost,
        Fact::Deleted,
        Fact::Fills,
        Fact::Statics,
        Fact::Made,
        Fact::Returned,
        Fact::Refusals,
        Fact::Code,
    ];

    /// The name of the round it starts, and whether that round may accept what this one refused.
    fn round(self) -> (&'static str, bool) {
        match self {
            Fact::Frozen => ("round: freezable types", false),
            Fact::Records => ("round: record views", false),
            Fact::LeftOut => ("round: left out fields", false),
            Fact::Copies => ("round: copies of records", false),
            Fact::Views => ("round: views known too late", true),
            Fact::Lost => ("round: writes a record loses", false),
            Fact::Deleted => ("round: deleted or added properties", true),
            Fact::Fills => ("round: stopped fills", false),
            Fact::Statics => ("round: static members", false),
            Fact::Made => ("round: made interfaces", true),
            Fact::Returned => ("round: returned objects", true),
            Fact::Refusals => ("round: record refusals", false),
            Fact::Code => ("round: known too late", false),
        }
    }
}
