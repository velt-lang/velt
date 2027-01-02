//! The regular expressions of a release build for WebAssembly, compiled by the build: std's own pattern
//! compiler (std/generate/patterns.velt), built once for this `velt` into the build cache as the hosts of
//! source generators are ([`super::host`]), runs over the patterns of the program, and the module has their
//! programs in place of the code that compiles patterns, 48 KB of it compressed.
//!
//! The first such build on a machine builds the host, as the first that parses JSON builds that one's: what is
//! in the module follows from the program and the toolchain alone, not from what a cache holds. `velt cache warm`
//! has it built ahead. `VELT_REGEX_IMAGES=0` leaves the patterns to the program.

use super::{host, process};

/// What the host serves, as those of generators say it ([`super::shipped`]).
const MODULE: &str = "velt/generate/patterns";
const FUNCTION: &str = "compilePatterns";

/// The host is built as this file, beside std's own, and so as one of std's.
const ROOT: &str = "__velt_regex_host.velt";

/// The patterns are the program's: any of them may ask for a Unicode table.
fn source() -> String {
    format!(
"import {{ noteStdUse }} from \"velt/lang/intrinsics\";\nimport {{ {FUNCTION} }} from {MODULE:?};\n\nfunction main() {{\n  noteStdUse(\"regexTables\");\n  const served = [\n    {{ key: {MODULE:?}, fn: {FUNCTION:?}, run: {FUNCTION} }},\n  ];\n  served[0].run();\n}}\n"
    )
}

const ENV: &str = "VELT_REGEX_IMAGES";

/// Does the build compile the patterns?
pub(crate) fn on() -> bool {
    !std::env::var(ENV).is_ok_and(|v| v == "0")
}

/// What std's compiler makes of `patterns`, the flags of each before it (std/text/regex/image_read.velt), and the
/// files it was built from, as build-stamp entries: the program's are theirs too.
pub(crate) fn images(patterns: &[(&str, &str)]) -> Result<(String, Vec<String>), String> {
    let mut asked = number(2 * patterns.len());
    for text in patterns
        .iter()
        .flat_map(|(flags, pattern)| [flags, pattern])
    {
        asked += &number(text.len());
        asked += text;
    }
    made(&asked).map_err(|why| {
        let why = why.trim_end();
        format!("std's compiler of regular expressions did not run: {why}\nnote: with `{ENV}=0` the program compiles them itself, and is larger")
    })
}

fn made(asked: &str) -> Result<(String, Vec<String>), String> {
    let root = velt_loader::std_root()
        .ok_or("std is not found")?
        .join(ROOT);
    let serves = [(MODULE.to_string(), FUNCTION.to_string())];
    let ran = host::run_anyhow(&root, &source(), &serves, asked);
    let (out, files) = ran.map_err(|e| match e {
        process::RunError::Failed(why) => why,
        process::RunError::TimedOut(limit) => {
            format!("it ran longer than {}", process::show_duration(limit))
        }
    })?;
    let text = String::from_utf8(out).map_err(|_| "it gave no text".to_string())?;
    Ok((text, files))
}

/// `n` as image_read.velt's `number` reads it.
fn number(mut n: usize) -> String {
    let mut out = String::new();
    while n >= 32 {
        out.push(char::from(b'0' + 32 + (n & 31) as u8));
        n >>= 5;
    }
    out.push(char::from(b'0' + n as u8));
    out
}

/// Builds the host, unless it is there (`velt cache warm`).
pub(crate) fn build() -> Result<(), String> {
    images(&[("", "a")]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn a_number_is_five_bits_a_character() {
        for (n, text) in [
            (0, "0"),
            (31, "O"),
            (32, "P1"),
            (1000, "XO"),
            (1 << 10, "PP1"),
        ] {
            assert_eq!(number(n), text, "{n}");
        }
    }
}
