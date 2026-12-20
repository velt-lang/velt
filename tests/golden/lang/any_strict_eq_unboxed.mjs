// Node twin of any_strict_eq_unboxed.velt.
const Comment = Symbol("Comment");
const Text = Symbol.for("Text");

let flag = false;
function flip() {
  flag = !flag;
  return flag;
}

let sym = Comment;
function nextSym() {
  sym = Text;
  return Comment;
}

function show(label, xs) {
  const t = [];
  const f = [];
  const c = [];
  const n = [];
  const s = [];
  for (const x of xs) {
    t.push(x === true);
    f.push(false === x);
    c.push(x === Comment);
    n.push(x === null);
    s.push(x !== "abc");
  }
  console.log(label, t.join(","), f.join(","), c.join(","), n.join(","), s.join(","));
}

function main() {
  const local = Symbol("local");
  const maybe = [true, undefined];
  const xs = [true, false, maybe[0], maybe[1], 1, 0, "true", "abc", "ab" + "c", null, undefined, Comment, Text, local, {}];
  show("all", xs);
  console.log(xs.map((x) => x === undefined).join(","), xs.map((x) => undefined !== x).join(","));
  const t = Text;
  console.log(t === Text, Text === t, t === Comment, t === local, local === t);
  const u = Symbol.for("Text");
  console.log(u === Text, u !== Text);
  flag = false;
  console.log(flag === flip(), flag);
  console.log(flip() === flag, flag);
  sym = Comment;
  console.log(sym === nextSym(), sym === Text);
  const b = true;
  const yes = true;
  console.log(b === yes, yes === b, yes !== b);
}
main();
