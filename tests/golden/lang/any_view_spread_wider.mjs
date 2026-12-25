// A spread of an object held as `any` and seen as a type that lacks some of its keys: the object
// stays one, whose getters run at each read and which writes reach, and the spread copies all its
// keys, in their order (#6237). Node twin: any_view_spread_wider.mjs.

const box = { n: 0 };

function make()      {
  return {
    name: "lamp",
    get count()         {
      box.n += 1;
      return box.n;
    },
    stock: 3,
  };
}

const item = make()           ;
const one = { ...item };
console.log(one.count, box.n);
console.log(item.count, item.count, box.n);
const { name, ...rest } = item;
console.log(name, rest.count, Object.keys(rest).join(), box.n);

// A setter beside the getter.
let held = 1;

function both()      {
  return {
    get price()         {
      return held;
    },
    set price(v        ) {
      held = v * 2;
    },
    name: "s",
    tags: [1, 2],
  };
}

const seen = both()        ;
const copy = { ...seen };
seen.price = 5;
copy.price = 7;
console.log(held, seen.price, JSON.stringify(copy));

// Fields without accessors: writes on either side, and keys the literal names too.
function plain()      {
  return { z: 1, name: "a", stock: 3, price: 2, none: undefined };
}

const src = plain();
const view = src        ;
const a = { stock: 0, ...view };
const b = { ...view, stock: 9, name: "b" };
src.price = 5;
view.price += 1;
console.log(a.stock, a.price, JSON.stringify(a), Object.keys(a).join());
console.log(b.stock, b.price, JSON.stringify(b), Object.keys(b).join());
console.log(src.price, view.price, Object.keys({ ...b, ...view }).join());

// An instance of a class.
class Lamp {
  name = "k";
  price = 1;
  watts = 5;
  raise()       {
    this.price++;
  }
}

const lamp = new Lamp();
const unknown          = lamp;
const sold = unknown        ;
const before = { ...sold };
lamp.raise();
console.log(sold.price, JSON.stringify(before));

// In a list, and one that may be missing.
const rows      = [
  { name: "x", price: 1, t: "x" },
  { name: "y", price: 2 },
];
const items = rows          ;
const twice = items.map((i) => ({ ...i, price: i.price * 2 }));
rows[0].price = 7;
console.log(JSON.stringify(twice), items[0].price);
console.log(JSON.stringify({ ...items.find((i) => i.name == "x") }));
console.log(JSON.stringify({ q: 1, ...items.find((i) => i.name == "none") }));
