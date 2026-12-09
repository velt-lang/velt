// Comparators reading a typed proxy's fields, refused where a function type allows no throw
// (`sort`), passed in ways no expression traces to one function: a wrapper arrow calling a named
// function or a method, a user function's function-type parameter (plain and generic), a `let`
// (local and module-level), a conditional, an object property, an array element and a call's
// result. Only the functions passed as values, and the functions they name, lose their errors
// (#4396); the program's other reads keep them, and a `catch` takes them as in Node.
// Node 22 twin of proxy_typed_field_fallback_shapes.velt.
class SigxError extends Error {}

class Item {
  name;
  rank;
  constructor(name, rank) {
    this.name = name;
    this.rank = rank;
  }
}

let failing = "nope";

function proxied(name, rank) {
  return new Proxy(new Item(name, rank), {
    get(t, k, r) {
      if (k === failing) {
        throw new SigxError("read " + String(k));
      }
      return Reflect.get(t, k, r);
    },
  });
}

const items = [proxied("c", 3), proxied("a", 1), proxied("b", 2)];

function byRank(x, y) {
  return x.rank - y.rank;
}

function byName(x, y) {
  return x.name < y.name ? 1 : x.name > y.name ? -1 : 0;
}

class Cmp {
  byRank(x, y) {
    return y.rank - x.rank;
  }
}

function sortWith(cmp) {
  items.sort(cmp);
}

function sortBy(xs, cmp) {
  xs.sort(cmp);
}

let moduleCmp = (a, b) => a.name.length - b.name.length + a.rank - b.rank;

function order() {
  return items.map((it) => it.name).join("");
}

function sorts() {
  const cc = new Cmp();
  items.sort((a, b) => byName(a, b));
  console.log("wrapper", order());
  items.sort((a, b) => cc.byRank(a, b));
  console.log("method wrapper", order());
  sortWith(byRank);
  console.log("parameter", order());
  sortBy(items, byName);
  console.log("generic parameter", order());
  let cmp = byRank;
  items.sort(cmp);
  console.log("let", order());
  items.sort(moduleCmp);
  console.log("module let", order());
  const desc = items.length > 5;
  items.sort(desc ? byRank : byName);
  console.log("conditional", order());
  const table = { byRank: byRank };
  items.sort(table.byRank);
  console.log("property", order());
  const list = [byName];
  items.sort(list[0]);
  console.log("element", order());
  items.sort((() => byRank)());
  console.log("call result", order());
}

function read() {
  return items[0].name;
}

async function readLater() {
  return items[1].name;
}

async function main() {
  sorts();
  for (const key of ["name", "rank"]) {
    failing = key;
    try {
      console.log("read", read());
    } catch (e) {
      console.log(key, "read caught", e instanceof SigxError, e.message);
    }
    items.forEach((it) => {
      try {
        console.log("callback", it.name, it.rank);
      } catch (e) {
        console.log(key, "callback caught", e instanceof SigxError);
      }
    });
    const arrow = () => items[2].rank + items[2].name.length;
    try {
      console.log("arrow", arrow());
    } catch (e) {
      console.log(key, "arrow caught", e instanceof SigxError);
    }
    await readLater()
      .then((v) => console.log("later", v))
      .catch((e) => console.log(key, "later caught", e instanceof SigxError));
    failing = "nope";
  }
  console.log("done", order());
}

main();
