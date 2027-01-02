class Box {
  name = "box";
}
const proxy = new Proxy({ q: 1 }, {});
console.log(proxy.q);
const b = new Box();
const a = b;
console.log("note" in b);
a.note = "n";
console.log("note" in b);
