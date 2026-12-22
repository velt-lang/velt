// The source of a spread is evaluated once, also when it is an element or a field of what a call,
// a getter, `pop` or `await` gives, or its index has an effect (#5520): it was evaluated again
// for its length.
let calls = 0;
const rows = () => {
  calls++;
  return [["x", "y"]];
};
const count = (what, value) => {
  console.log(what, value, calls);
  calls = 0;
};
const join = (...parts) => parts.join();

count("alone", [...rows()[0]]);
count("before", [...rows()[0], "q"]);
count("after", ["q", ...rows()[0]]);
count("two", [...rows()[0], ...rows()[0]]);
count("arguments", join("p", ...rows()[0], "q"));

const box = () => {
  calls++;
  return { f: ["f"], g: [["g"]] };
};
count("a field", [...box().f, ...box().g[0]]);

class Holder {
  static made = 0;
  list = ["l"];
  get rows() {
    calls++;
    return [["r"]];
  }
  constructor() {
    Holder.made++;
  }
}

const holder = new Holder();
count("a getter", [...holder.rows[0], "q"]);
count("new", [...new Holder().list, Holder.made]);

const stack = [[["a"]], [["b"]], [["c"]]];
count("pop", [...stack.pop()[0], ...stack.shift()[0], stack.length]);
const map = new Map([[1, [["m"]]]]);
const key = () => ++calls;
count("a map", [...map.get(key())[0], "q"]);

const table = [["t0"], ["t1"], ["t2"]];
let i = 0;
count("an index", [...table[i++], ...table[i + 1], i]);
count("an index by a call", [...table[key()], "q"]);

async function later() {
  const load = async () => rows();
  count("await", [...(await load())[0], "q"]);
}
later();
