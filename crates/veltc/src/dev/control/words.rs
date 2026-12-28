//! The words of `velt dev --control` (docs/internals/contracts/cli.md "velt dev --control"): a JSON
//! object a line, commands in, events out. Under control 1 none is changed or removed.

use std::io::{BufRead, BufReader, Read};

use serde_json::{Number, Value};

/// The longest command line that is read.
const LONGEST: usize = 64 * 1024;

pub const COMMANDS: [&str; 3] = ["build", "restart", "stop"];

/// What may become of the running program's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restart {
    /// Kept where the change can be swapped in.
    Allowed,
    /// Kept: what can't be swapped in is not taken.
    Never,
    /// Given up.
    Always,
}

/// A build that was asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub id: Number,
    pub restart: Restart,
}

#[derive(Debug, PartialEq)]
pub enum Input {
    Build(Order),
    /// `stop`, or the end of the input.
    Stop,
    /// A line that is no command, and why.
    Bad(String, String),
}

/// Reads commands from `input` and gives each to `each`, [`Input::Stop`] last.
pub fn read(input: impl Read, mut each: impl FnMut(Input)) {
    let mut input = BufReader::new(input);
    let mut line = vec![];
    loop {
        line.clear();
        let read = (&mut input)
            .take(LONGEST as u64 + 1)
            .read_until(b'\n', &mut line);
        if let Err(e) = &read {
            return each(cannot(e));
        }
        // The end, also of a line that was cut off: no command that was meant to be one.
        if !matches!(read, Ok(1..)) || (line.last() != Some(&b'\n') && line.len() <= LONGEST) {
            return each(Input::Stop);
        }
        let given = if line.last() == Some(&b'\n') {
            command(String::from_utf8_lossy(&line).trim_end())
        } else {
            let start = String::from_utf8_lossy(&line[..200]).into_owned();
            if let Err(e) = input.skip_until(b'\n') {
                return each(cannot(&e));
            }
            Input::Bad(start, format!("a command has at most {LONGEST} bytes"))
        };
        let last = given == Input::Stop;
        each(given);
        if last {
            return;
        }
    }
}

/// The end of an input that can't be read, which says why to people.
fn cannot(why: &std::io::Error) -> Input {
    crate::style::line(format_args!("velt dev: cannot read the input: {why}"));
    Input::Stop
}

fn command(line: &str) -> Input {
    parsed(line).unwrap_or_else(|why| Input::Bad(line.into(), why))
}

fn parsed(line: &str) -> Result<Input, String> {
    let value: Value = serde_json::from_str(line).map_err(|e| format!("no JSON: {e}"))?;
    let what = (value.get("do").and_then(Value::as_str)).ok_or("no command: `do` is missing")?;
    if what == "stop" {
        return Ok(Input::Stop);
    }
    if !COMMANDS.contains(&what) {
        return Err(format!("unknown command `{what}`"));
    }
    let flag = |name: &str, default: bool| match value.get(name) {
        None => Ok(default),
        Some(v) => (v.as_bool()).ok_or(format!("`{name}` is true or false")),
    };
    // Read, and nothing begins ahead of need yet.
    flag("spare", false)?;
    let restart = match (what, flag("restart", true)?) {
        ("restart", _) => Restart::Always,
        (_, true) => Restart::Allowed,
        (_, false) => Restart::Never,
    };
    match value.get("id") {
        Some(Value::Number(id)) => Ok(Input::Build(Order {
            id: id.clone(),
            restart,
        })),
        _ => Err(format!("`{what}` needs an `id`, a number")),
    }
}

/// The line of event `name` with `fields`, whose values are JSON.
pub fn event(name: &str, fields: &[(&str, String)]) -> String {
    let mut line = format!("{{\"event\":\"{name}\"");
    for (field, json) in fields {
        line.push_str(&format!(",\"{field}\":{json}"));
    }
    line.push_str("}\n");
    line
}

/// `text` as a JSON string.
pub fn text(text: &str) -> String {
    Value::from(text).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(input: &str) -> Vec<Input> {
        let mut found = vec![];
        read(input.as_bytes(), |i| found.push(i));
        found
    }

    fn build(id: Number, restart: Restart) -> Input {
        Input::Build(Order { id, restart })
    }

    #[test]
    fn commands_are_read_until_the_end() {
        let lines = "{\"do\":\"build\",\"id\":7}\r\n\
                     {\"do\":\"build\",\"id\":1.5,\"restart\":false,\"spare\":true,\"more\":[]}\n\
                     {\"id\":-8,\"do\":\"restart\",\"restart\":false}\n";
        let builds = [
            build(7.into(), Restart::Allowed),
            build(Number::from_f64(1.5).unwrap(), Restart::Never),
            build((-8).into(), Restart::Always),
        ];
        let stopped = |rest: &str| {
            let found = all(&format!("{lines}{rest}"));
            assert_eq!(found[..3], builds);
            assert_eq!(found[3..], [Input::Stop], "{rest}");
        };
        stopped("");
        stopped("{\"do\":\"stop\"}\n{\"do\":\"build\",\"id\":9}\n");
        // A starter that ended while it wrote.
        stopped("{\"do\":\"build\",\"id\":9}");
    }

    #[test]
    fn a_line_that_is_no_command_is_said_and_passed_over() {
        let long = "x".repeat(3 * LONGEST);
        for (line, why) in [
            ("", "no JSON"),
            ("build", "no JSON"),
            ("[1]", "`do` is missing"),
            ("{\"do\":\"dance\",\"id\":1}", "unknown command `dance`"),
            ("{\"do\":\"build\"}", "needs an `id`"),
            ("{\"do\":\"build\",\"id\":\"7\"}", "needs an `id`"),
            ("{\"do\":\"build\",\"id\":7,\"restart\":0}", "`restart` is"),
            (&*long, "at most"),
        ] {
            let found = all(&format!("{line}\n{{\"do\":\"restart\",\"id\":1}}\n"));
            let [Input::Bad(said, message), after, Input::Stop] = &found[..] else {
                panic!("{line}: {found:?}");
            };
            assert!(line.starts_with(said) && message.contains(why), "{message}");
            assert_eq!(*after, build(1.into(), Restart::Always));
        }
    }

    #[test]
    fn an_event_is_one_line() {
        let fields = [("id", "7".to_string()), ("reason", text("a \"b\"\nc"))];
        let line = event("restarted", &fields);
        assert_eq!(
            line,
            "{\"event\":\"restarted\",\"id\":7,\"reason\":\"a \\\"b\\\"\\nc\"}\n"
        );
    }
}
