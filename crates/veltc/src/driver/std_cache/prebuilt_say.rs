//! What the link of a hook library says of its end.

/// The argument of `velt cache hook-library` that makes it say how the link ended ([`say_link`]), before
/// the library's name.
pub(crate) const SAY: &str = "--say";

/// How `velt cache hook-library --say` ended (`linked`), as its exit code, said on its standard
/// error, which is `velt dev`'s (the host's `-v`): "velt: std's prebuilt hook library is linked",
/// or why not. A standard error that is gone (`velt dev` ended) changes nothing: the library is
/// stored either way.
pub(crate) fn say_link(name: &str, linked: Result<(), String>) -> std::process::ExitCode {
    let line = match &linked {
        Ok(()) => " is linked".to_string(),
        Err(e) => format!(": its link failed: {}", one_line(e)),
    };
    crate::style::line(format_args!("velt: {name}{line}"));
    match linked {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(_) => std::process::ExitCode::from(1),
    }
}

/// How long [`one_line`] keeps a message: with the line's start, under the 512 bytes of the
/// smallest `PIPE_BUF`, so the line is one write no other process cuts (`style::line`).
const SAID_MAX: usize = 400;

/// `why` (a linker's message and output, over several lines) as one line of at most
/// [`SAID_MAX`] bytes: its lines joined with ` | `, cut at a character boundary with `…`.
fn one_line(why: &str) -> String {
    let mut s = (why.lines())
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" | ");
    if s.len() > SAID_MAX {
        let mut end = SAID_MAX - '…'.len_utf8();
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
        s.push('…');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::{one_line, SAID_MAX};

    /// A linker's message over several lines is said on one, short enough for one write.
    #[test]
    fn a_failed_link_is_said_on_one_short_line() {
        let why = "linker `cc` failed (exit code 1)\n  ld: symbol not found\n\n  clang: error\n";
        assert_eq!(
            one_line(why),
            "linker `cc` failed (exit code 1) | ld: symbol not found | clang: error"
        );
        let long = format!("linker failed\n{}", "é".repeat(600));
        let said = one_line(&long);
        assert!(said.len() <= SAID_MAX, "{}", said.len());
        assert!(said.starts_with("linker failed | é") && said.ends_with('…'));
    }
}
