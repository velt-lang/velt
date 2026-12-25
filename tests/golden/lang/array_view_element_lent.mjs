// A `string[]` made from an `any` stands for the `any`'s array. A call that is given an element of
// it keeps that element, whatever it does to the array through the `any`, or by reading another
// `string[]` made from it.
class Item {
  name;
  constructor(name) {
    this.name = name;
  }
}
let made = 0;
function text(s) {
  made += 1;
  return `${s}, a text that takes a block, number ${made}`;
}
function filterReplaced() {
  const source = [text("a"), text("b")];
  const list = source;
  const kept = list.filter((x) => {
    source[0] = text("new");
    return x.startsWith("a");
  });
  console.log("filter, replaced:", kept.join(" / "));
}
function filterAgain() {
  const source = [text("a"), text("b")];
  const list = source;
  const kept = list.filter((x) => {
    source[0] = text("new");
    const again = source;
    console.log(again[0], "|", x);
    return x.startsWith("a");
  });
  console.log("filter, read again:", kept.join(" / "));
}
function filterGrown() {
  const source = [text("a"), text("b")];
  const list = source;
  const kept = list.filter((x) => {
    source[0] = text("new");
    for (let i = 0; i < 100; i++) {
      source.push("more");
    }
    const again = source;
    console.log(again.length, x);
    return x.startsWith("a");
  });
  console.log("filter, grown:", kept.join(" / "));
}
function filterShrunk() {
  const source = [text("a"), text("b")];
  const list = source;
  const kept = list.filter((x) => {
    source.length = 0;
    const again = source;
    console.log(again.length, x);
    return true;
  });
  console.log("filter, shrunk:", kept.join(" / "));
}
function filterItems() {
  const source = [new Item(text("a")), new Item(text("b"))];
  const list = source;
  const kept = list.filter((x) => {
    source[0] = new Item(text("new"));
    const again = source;
    console.log(again[0].name, "|", x.name);
    return x.name.startsWith("a");
  });
  console.log("filter, objects:", kept.map((x) => x.name).join(" / "));
}
function lastReplaced() {
  const source = [text("a"), text("b")];
  const list = source;
  const found = list.findLast((x) => {
    source[1] = text("new");
    const again = source;
    console.log(again[1], "|", x);
    return x.startsWith("b");
  });
  console.log("findLast, replaced:", found ?? "none");
}
function lastShrunk() {
  const source = [text("a"), text("b")];
  const list = source;
  const found = list.findLast((x) => {
    source.length = 0;
    const again = source;
    console.log(again.length, x);
    return true;
  });
  console.log("findLast, shrunk:", found ?? "none");
}
// An array of its own, and one an `any` holds as well, as before.
function own() {
  const list = [text("a"), text("b")];
  const other = list;
  const kept = list.filter((x) => {
    other[0] = text("new");
    return x.startsWith("a");
  });
  console.log("own:", kept.join(" / "), list.length);
}
function call() {
  const source = [text("a"), text("b")];
  const list = source;
  const use = (x) => {
    source[0] = text("new");
    const again = source;
    console.log(again[0], "|", x);
  };
  use(list[0]);
  use(list[1]);
}
function useGrown(x, source) {
  for (let i = 0; i < 100; i++) {
    source.push("more");
  }
  const again = source;
  console.log(again.length, x);
}
function callGrown() {
  const source = [text("a"), text("b")];
  const list = source;
  useGrown(list[1], source);
}
function methods() {
  const source = [text("a"), text("b")];
  const list = source;
  const use = (x) => {
    source[0] = text("new");
    source[1] = text("last");
    const again = source;
    console.log(again[0], "|", x);
    return false;
  };
  list.forEach((x) => {
    use(x);
  });
  console.log("map:", list.map((x) => `${use(x)} ${x}`).join(" / "));
  console.log("some:", list.some(use), list.findIndex(use), list.findLastIndex(use));
  console.log("reduce:", list.reduce((sum, x) => (use(x) ? 0 : sum + x.length), 0));
}
let reads = 0;
const proxied = new Proxy([text("a"), text("b")], {
  get(target, key) {
    reads += 1;
    return key === "0" ? `read ${reads > 0}, a text that takes a block` : target[key];
  },
});
function useProxied(x) {
  const again = proxied;
  console.log(again[0], "|", x);
}
function callProxied() {
  const list = proxied;
  useProxied(list[0]);
  useProxied(list[1]);
}
call();
callGrown();
methods();
callProxied();
filterReplaced();
filterAgain();
filterGrown();
filterShrunk();
filterItems();
lastReplaced();
lastShrunk();
own();
