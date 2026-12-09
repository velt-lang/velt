// The Node twin of tests/golden/std/console_format_const.velt: `console.log` with a format string
// in a constant (#4542).
const LINE = "%s has %d items: %j";

function main() {
  const tag = "[%o]";
  console.log(LINE, "cart", 3, { ids: [1, 2], note: "a\"b" });
  console.log(tag, "x", 5);
  console.log(LINE, "only");
}

main();
