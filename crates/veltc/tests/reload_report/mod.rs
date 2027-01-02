//! A closure that changes a variable it captured is asked about when a task gets it, by a static that has the text
//! of the report. That says where in the source the change is, and is no table of a type: an edit that moves it is
//! swapped in, and what is reported then says the new place.

use super::*;

/// `rows` makes closures that change what they captured; `turn` gives one to a task, and keeps it as well once
/// `holds` says so.
const MAIN: &str = "import { holds } from \"./holds\";
type Row = { text: string; press: () => void };
let turns = 0;
function rows(): Row[] {
  let n = 0;
  const list: Row[] = [];
  list.push({ text: \"more\", press: () => { n += 1; } });
  list.push({ text: \"told\", press: () => { if (n > 1000) console.log(n); } });
  return list;
}
async function press(row: Row): Promise<string> {
  row.press();
  return row.text;
}
async function turn(): Promise<string> {
  const list = rows();
  const last = list.length - 2;
  if (!holds()) return await spawn(press(rows()[last]));
  const text = await spawn(press(list[last]));
  list[last].press();
  return text;
}
async function main() {
  while (true) {
    turns += 1;
    const text = await turn();
    if (turns % 10 == 0) console.log(`${text} of ${rows().length}, ${turns > 100 ? \"kept\" : \"new\"}`);
    await sleep(1);
  }
}
";
const MORE: &str = "  list.push({ text: \"more\"";
const ADDED: &str = "  list.push({\n    text: \"less\",\n    press: () => { n -= 1; },\n  });\n";

fn holds(yes: bool) -> String {
    format!("export function holds(): boolean {{ return {yes}; }}\n")
}

#[test]
fn a_handler_above_one_that_a_task_gets_is_swapped_in() {
    let dir = TestDir::new();
    let main = dir.path().join("main.velt");
    save(&dir.path().join("holds.velt"), holds(false));
    save(&main, MAIN);
    let dev = Dev::start_with_env(dir.path(), &["-v"], &[]);
    let says = |mark, line: &str| {
        (dev.wait_stderr(mark, line)).unwrap_or_else(|e| panic!("{e}"));
    };
    let prints = |mark, line: &str| {
        (dev.wait_stdout(mark, line)).unwrap_or_else(|e| panic!("{e}"));
    };
    says(Mark::default(), "velt dev: started");
    prints(Mark::default(), "more of 2, kept");

    // While closures are on their way to tasks: each added one changes the variable that the one below it changes.
    let with = |n: usize| MAIN.replacen(MORE, &format!("{}{MORE}", ADDED.repeat(n)), 1);
    for (text, rows) in [(with(1), 3), (with(2), 4)] {
        let mark = dev.mark();
        save(&main, &text);
        says(mark, "velt dev: hot-swapped ");
        prints(mark, &format!("more of {rows}, kept"));
        let said = dev.stderr_since(mark);
        assert!(!said.iter().any(|l| l.contains("restart")), "{said:?}");
    }

    // The code of the closure that is reported is the first version's; its place is the last one's.
    let mark = dev.mark();
    save(&dir.path().join("holds.velt"), holds(true));
    says(
        mark,
        "a closure that changes captured `n` (at main.velt:15:",
    );
}
