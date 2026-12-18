const COMMENT = Symbol("comment");
const TEXT = Symbol.for("text");
const log = [];
function seen(name, v) {
  log.push(name);
  return v;
}
function kind(n) {
  if (n.type === COMMENT) return "comment";
  if (TEXT === n.type) return "text";
  if (n.type === "div" || "span" === n.type) return "element";
  if (n.type === true) return "on";
  if (n.type === 1) return "one";
  return "other";
}
function matches(v, s, b, n, y) {
  return [v === s, s === v, v === b, b === v, v === n, n === v, v === y, y === v, v !== s, n !== v].map((x) => x ? "1" : "0").join("");
}
function main() {
  const types = [COMMENT, TEXT, "div", "span", "p", true, false, 1, 1.5, "1", null, void 0, {}, () => 1];
  for (const type of types) {
    console.log(kind({ type, key: null }));
  }
  const text = ["te", "xt"].join("");
  const local = Symbol("local");
  const values = [text, "text", "", true, false, 0, -0, NaN, 7, local, Symbol("local"), null, void 0, [], {}];
  for (const v of values) {
    console.log(matches(v, text, true, 7, local), matches(v, "", false, 0, COMMENT), matches(v, "x", false, NaN, TEXT));
  }
  console.log(seen("a", 1) === seen("b", 1), seen("c", "s") === seen("d", "s"), log.join(""));
  const node = { type: "a", key: "k" };
  const rename = () => {
    node.type = "b";
    return "a";
  };
  console.log(node.type === rename(), node.type);
  let name = "x";
  const change = () => {
    name = "y";
    return "x";
  };
  console.log(name === change(), name);
  let hits = 0;
  for (let i = 0; i < 1e3; i++) {
    const v = `item ${i % 10}`;
    if (v === `item ${i % 7}`) hits++;
    if (`item ${i % 3}` !== v) hits++;
  }
  console.log(hits);
}
main();
