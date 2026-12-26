// Node twin of proxy_callable_beside_class.velt: prints its .out.

// `call`, `apply` and `bind` of a proxy of a function work also in a program whose classes may be
// held through a proxy: a conversion from `any` and an `instanceof` make them so (#7006).
class Item {
  id = 2;
}

const handler = {
  get(t, k, r) {
    return Reflect.get(t, k, r);
  },
};
const named = new Proxy(
  function (x) {
    return this?.name + x;
  },
  handler,
);
const plain = new Proxy(
  function (x) {
    return this?.name + x;
  },
  {},
);
const o = { name: "a name long enough to be on the heap " };
const item = new Proxy(new Item(), handler);
console.log(item.id, item instanceof Item ? item.id : 0);
console.log(named.call(o, 1), named.apply(o, [2]), named.bind(o, 3)());
console.log(plain.call(o, 4), plain.apply(o, [5]), plain.bind(o)(6));

try {
  throw new Error("a message long enough to be on the heap");
} catch (e) {
  if (e instanceof Error) {
    console.log(e.message, named.apply(o, [7]));
  }
}
