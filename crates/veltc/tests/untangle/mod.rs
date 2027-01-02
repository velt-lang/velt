//! The lines of several processes that write to one standard error, taken apart.

/// The lines of `velt dev`'s supervisor (`velt dev: …`) and of a hook library's link
/// (`velt: std's prebuilt hook library…`, or that of the lasting modules) cut out of `raw`, what four
/// processes wrote to one standard error: the rest, the host's lines and the runtime's counters, and those lines. Each
/// of those lines is one write (`style::line`), which no other process cuts, but it may cut the
/// runtime's counters line, which is written in pieces (`rc stats: retain=velt dev: started in
/// 5 ms` and `204 release=…` on the next line). A line not yet complete stays where it is.
pub fn untangle(raw: &str) -> (String, Vec<String>) {
    const OTHERS: [&str; 3] = [
        "velt dev: ",
        "velt: std's prebuilt hook library",
        "velt: the library of std's lasting modules",
    ];
    let (mut rest, mut others) = (String::new(), vec![]);
    let mut text = raw;
    loop {
        let next = (OTHERS.iter())
            .filter_map(|m| text.find(m))
            .min()
            .and_then(|at| Some((at, at + text[at..].find('\n')?)));
        let Some((at, end)) = next else {
            rest.push_str(text);
            return (rest, others);
        };
        rest.push_str(&text[..at]);
        others.push(text[at..=end].to_string());
        text = &text[end + 1..];
    }
}

/// The counters line cut by the supervisor's line, and a link's line not yet complete.
#[test]
fn untangle_cuts_the_other_lines_out_of_the_counters() {
    let raw = "prebuilt hooks: std/lang/string/trim: no object\nrc stats: retain=velt dev: \
               program exited (0)\n204 releavelt: the library of std's lasting modules is linked\n\
               se=204\nvelt: std's prebuilt hook lib";
    let (host, others) = untangle(raw);
    assert_eq!(
        host,
        "prebuilt hooks: std/lang/string/trim: no object\nrc stats: retain=204 release=204\n\
         velt: std's prebuilt hook lib"
    );
    let lasting = "velt: the library of std's lasting modules is linked\n";
    assert_eq!(others, ["velt dev: program exited (0)\n", lasting]);
}
