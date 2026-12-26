//! A cached object's manifest (module docs of `prebuilt`): its object's key, entry points,
//! thread-local values, process statics, what of it a running program holds, and the std files
//! it was compiled from.

use velt_common::std_hooks::prebuilt;

use super::MANIFEST_HEADER;

/// What a manifest holds (module docs).
pub(super) struct Manifest {
    pub object: String,
    pub entries: Vec<String>,
    pub files: Vec<String>,
    pub tls: Vec<String>,
    pub statics: Vec<String>,
    /// `held` lines: what of the object a running program holds (`prebuilt_object::held`).
    pub held: Vec<String>,
    /// What each entry reaches outside the object (`outside::object_reaches`).
    pub reach: Vec<String>,
}

impl Manifest {
    pub fn parse(text: &str) -> Option<Manifest> {
        let mut lines = text.lines();
        if lines.next()? != MANIFEST_HEADER {
            return None;
        }
        let object = lines.next()?.strip_prefix("object ")?.to_string();
        let mut entries = vec![];
        let mut files = vec![];
        let mut tls = vec![];
        let mut statics = vec![];
        let mut held = vec![];
        let mut reach = vec![];
        for line in lines {
            if let Some(e) = line.strip_prefix("entry ") {
                entries.push(e.to_string());
            } else if let Some(t) = line.strip_prefix("tls ") {
                velt_vir::tls::TlsCall::of_symbol(t)?;
                tls.push(t.to_string());
            } else if let Some(t) = line.strip_prefix("static ") {
                prebuilt::of_static_symbol(t)
                    .map(|_| ())
                    .or_else(|| super::entries::word_of(t).map(|_| ()))?;
                statics.push(t.to_string());
            } else if let Some(f) = line.strip_prefix("held ") {
                held.push(f.to_string());
            } else if let Some(r) = line.strip_prefix("reach ") {
                reach.push(r.to_string());
            } else if line.starts_with("file ") {
                files.push(line.to_string());
            } else {
                return None;
            }
        }
        Some(Manifest {
            object,
            entries,
            files,
            tls,
            statics,
            held,
            reach,
        })
    }

    pub fn render(&self) -> String {
        let mut s = format!("{MANIFEST_HEADER}\nobject {}\n", self.object);
        for e in &self.entries {
            s.push_str(&format!("entry {e}\n"));
        }
        for t in &self.tls {
            s.push_str(&format!("tls {t}\n"));
        }
        for t in &self.statics {
            s.push_str(&format!("static {t}\n"));
        }
        for f in &self.held {
            s.push_str(&format!("held {f}\n"));
        }
        for r in &self.reach {
            s.push_str(&format!("reach {r}\n"));
        }
        for f in &self.files {
            s.push_str(f);
            s.push('\n');
        }
        s
    }
}
