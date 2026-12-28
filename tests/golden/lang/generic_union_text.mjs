// A generic union still uses the contained value's conversion rules.
class Primitive {
  [Symbol.toPrimitive](hint) { return hint; }
}

function show(x) {
  const xs = [x, x];
  const nested = [xs, xs];
  console.log(nested.join("/"), nested.toString(), String(xs), xs.concat(xs).join(":"));
  console.log(String(x), `${x}`, x + "", "[" + [x].join("-") + "]");
}

function both(x) {
  show(x);
  show(x);
}

function marks(x) {
  console.log(String(x));
  try { console.log(`${x}`); } catch (e) { console.log(e instanceof TypeError); }
  try { console.log(x + ""); } catch (e) { console.log(e instanceof TypeError); }
  try { console.log([x].join(",")); } catch (e) { console.log(e instanceof TypeError); }
}

async function later(x) {
  console.log(x, String(x), `${x}`, x + "", "[" + [x, x].join("/") + "]");
}

function dateText(x, expected) {
  console.log(String(x) === expected, `${x}` === expected, x + "" === expected, [x].join() === expected);
}

function list(x) {
  let calls = "";
  const values = () => {
    calls += "v";
    return [x, x];
  };
  const separator = () => {
    calls += "s";
    return "/";
  };
  console.log(values().join(separator()), calls);
  const pair = values();
  console.log(pair.join(), pair.toString(), calls);
}

async function main() {
  both({ x: 1 });
  both([1, [2, null], null, 3]);
  both(new Error("oops"));
  both({ toString() { return "own"; }, valueOf() { return 4; } });
  both(new Primitive());
  both(new Proxy({ toString() { return "target"; } }, {}));
  both(-0);
  both(null);
  both(undefined);
  both("inside");
  both(BigInt("-123456789012345678901234567890"));
  list(BigInt(9));
  list({ toString() { return "item"; } });
  list(7);
  const d = new Date(0);
  dateText(d, d.toString());
  dateText(d, d.toString());
  marks(Symbol("s"));
  marks(Symbol("s"));
  await later(BigInt(9));
  await later(BigInt(-9));
  await later(null);
  show(42);
  show("fixed");
}

await main();
