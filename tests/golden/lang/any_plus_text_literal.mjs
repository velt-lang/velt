// The program without its types.
const order = [];

function side(first) {
  order.push("side");
  return first ? "left" : "right";
}

function held(v) {
  order.push("held");
  return v;
}

function tagged(u, z) {
  return u.kind + z + u.kind;
}

function joined(t, z) {
  return t + z + "|" + z + t;
}

class Row {
  side = "left";
  one = "one";
  text(z) {
    return this.side + z + this.one + z;
  }
}

function main() {
  const values = ["zz", 5, null, undefined, true, [1, 2], { a: 1 }];
  const one = "one";
  const s = side(true);
  for (const z of values) {
    console.log(s + z, z + s, one + z, z + one);
  }
  console.log(tagged({ kind: "b", s: "q" }, "-"), tagged({ kind: "a", n: 1 }, 2));
  console.log(joined("right", 3), joined(s, null));
  const row = new Row();
  row.side = "right";
  console.log(row.text(1), row.text("é"));
  // The operands in the order written, each once.
  order.length = 0;
  console.log(side(false) + held("!"), held("!") + side(true), order.join());
  let all = "";
  all += s;
  all += one;
  const maybe = order.length > 0 ? s : null;
  console.log(all, maybe + all, all + maybe);
  // An object's `valueOf` is asked, as `+` does.
  const priced = { valueOf: () => 7, toString: () => "text" };
  console.log(s + priced, priced + s);
}

main();
