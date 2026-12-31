//! For measuring only: what the look for views reads, as text (`VELT_VIEWS_DUMP=<file>`, the last round's).

use super::lists::Sites;
use super::uses::Uses;
use crate::ctx::Ctx;
use crate::hir::TyId;

impl Ctx<'_> {
    pub(super) fn dump_views(
        &self,
        (casts, sources): (&[TyId], &[TyId]),
        sites: &Sites,
        uses: &Uses,
        cast: &[(TyId, TyId)],
    ) {
        let Some(to) = std::env::var_os("VELT_VIEWS_DUMP") else {
            return;
        };
        let t = |t: &TyId| self.display(*t);
        let o = |t: &Option<TyId>| t.map_or("?".to_string(), |t| self.display(t));
        let v = &self.object_impls.views;
        let mut out: Vec<String> = vec![];
        let mut all = |tag: &str, of: Vec<String>| {
            out.extend(of.into_iter().map(|x| format!("{tag}\t{x}")));
        };
        all("casts", casts.iter().map(t).collect());
        all("sources", sources.iter().map(t).collect());
        let from = v.casts_from.iter();
        all(
            "casts_from",
            from.map(|(a, b)| format!("{} -> {}", o(a), t(b))).collect(),
        );
        all("members", v.members.iter().map(t).collect());
        all("elements", v.elements.iter().map(t).collect());
        all("given", v.given.iter().map(|g| t(&g.0)).collect());
        all("looked", v.looked.iter().map(t).collect());
        let pairs = v.pairs.iter();
        all(
            "pairs",
            pairs
                .map(|(a, b)| format!("{} -> {}", t(a), t(b)))
                .collect(),
        );
        let writes = v.writes.iter();
        all(
            "noted_writes",
            writes
                .map(|w| format!("{} .{} {}", o(&w.0), w.1, w.2))
                .collect(),
        );
        let writes = uses.writes.iter();
        let write =
            |w: &super::Write| format!("{} .{} = {} {}", o(&w.at), w.name, o(&w.value), w.delete);
        all("writes", writes.map(write).collect());
        all("dynamic", uses.dynamic.clone());
        all("names", uses.names.iter().cloned().collect());
        all("to_any", uses.to_any.iter().map(t).collect());
        all("placed", uses.placed.iter().map(t).collect());
        let (kept, every) = sites.told();
        all("sites_kept", kept.iter().map(t).collect());
        all("sites_all", every.iter().map(t).collect());
        all(
            "record_casts",
            cast.iter()
                .map(|(a, b)| format!("{} -> {}", t(a), t(b)))
                .collect(),
        );
        out.sort();
        _ = std::fs::write(to, out.join("\n") + "\n");
    }
}
