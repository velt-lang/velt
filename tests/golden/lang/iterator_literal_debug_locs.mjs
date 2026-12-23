// Node twin of iterator_literal_debug_locs.velt.
const rawToReactive = new WeakMap();

function createReactiveIterator(innerIterator, wrapValues) {
  return {
    next() {
      const { value, done } = innerIterator.next();
      if (done) {
        return { value: undefined, done: true };
      }
      const wrappedValue = wrapValues && value && typeof value === "object"
        ? (rawToReactive.get(value) || value)
        : value;
      return { value: wrappedValue, done: false };
    },
    [Symbol.iterator]() {
      return this;
    },
  };
}

function main() {
  const m = new Map([["a", 1], ["b", { k: 2 }], ["c", null]]);
  const it = createReactiveIterator(m.values(), true);
  for (const v of it) {
    console.log(JSON.stringify(v));
  }
}

main();
