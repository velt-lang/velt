//! Running a linker that takes Windows' arguments (`link.exe`, `lld-link`), through a response
//! file when the arguments don't fit a command line.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A command line Windows starts safely (its limit is 32,767 characters): a link with more goes
/// through a response file. A debug build linking std cache objects has one path per std function.
const COMMAND_LINE_LIMIT: usize = 24_000;

/// Run a linker taking Windows' arguments (`link.exe`, `lld-link`): when Windows runs it and they
/// won't fit a command line, from a response file beside `output`.
pub(crate) fn run_coff_linker(
    mut cmd: Command,
    args: Vec<OsString>,
    output: &Path,
) -> Result<(), String> {
    let length: usize = args.iter().map(|a| a.len() + 3).sum();
    if !cfg!(windows) || length < COMMAND_LINE_LIMIT {
        cmd.args(args);
        return crate::run_linker(cmd);
    }
    let mut name = output.as_os_str().to_owned();
    name.push(".link.rsp");
    let file = PathBuf::from(name);
    std::fs::write(&file, response_file(&args))
        .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    let mut at = OsString::from("@");
    at.push(&file);
    cmd.arg(at);
    let linked = crate::run_linker(cmd);
    let _ = std::fs::remove_file(&file);
    linked
}

/// `args` as a response file, one quoted argument per line, in the UTF-16 with a byte order mark
/// that both `link.exe` and `lld-link` read. Backslashes are literal unless they come before a
/// quote, as the closing one does after a directory's trailing `\`: doubled there.
fn response_file(args: &[OsString]) -> Vec<u8> {
    let mut text = String::new();
    for a in args {
        text.push('"');
        let mut backslashes = 0;
        for c in a.to_string_lossy().chars() {
            match c {
                '\\' => backslashes += 1,
                '"' => {
                    text.extend(std::iter::repeat_n('\\', backslashes + 1));
                    backslashes = 0;
                }
                _ => backslashes = 0,
            }
            text.push(c);
        }
        text.extend(std::iter::repeat_n('\\', backslashes));
        text.push_str("\"\r\n");
    }
    let mut bytes = vec![0xff, 0xfe];
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_response_file_holds_each_argument_quoted_in_utf16() {
        let args = [
            OsString::from("/OUT:C:\\a b\\c.exe"),
            OsString::from("x.obj"),
        ];
        let bytes = response_file(&args);
        assert_eq!(bytes[..2], [0xff, 0xfe]);
        let units: Vec<u16> = (bytes[2..].chunks(2))
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        let text = String::from_utf16(&units).unwrap();
        assert_eq!(text, "\"/OUT:C:\\a b\\c.exe\"\r\n\"x.obj\"\r\n");
    }

    #[test]
    fn a_response_file_keeps_a_closing_quote_after_backslashes() {
        let text = |arg: &str| {
            let bytes = response_file(&[OsString::from(arg)]);
            let units: Vec<u16> = (bytes[2..].chunks(2))
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            String::from_utf16(&units).unwrap()
        };
        assert_eq!(text("/LIBPATH:C:\\kit\\"), "\"/LIBPATH:C:\\kit\\\\\"\r\n");
        assert_eq!(text("a\\\"b"), "\"a\\\\\\\"b\"\r\n");
        assert_eq!(text("a\\b"), "\"a\\b\"\r\n");
    }
}
