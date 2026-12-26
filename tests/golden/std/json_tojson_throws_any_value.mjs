// What a `toJSON` throws reaches the `catch` around `JSON.stringify` as it was thrown, also when it
// is no `Error`: a text, a number, `null`, `undefined`, an object, and errors beside them. A `catch`
// of `unknown` gets the value, as in JavaScript.
class Bad extends Error {
  code = 7;
}

const point = { x: 1, y: [2] };
const values = ["text", 42, null, undefined, point, true, new Bad("bad"), new TypeError("type")];

let now = null;

class Holder {
  toJSON() {
    throw now;
  }
}

const own = {
  toJSON: () => {
    throw now;
  },
};

const getter = {
  get part() {
    throw now;
  },
};

function kind(e) {
  if (e instanceof Bad) {
    return `Bad ${e.code}`;
  }
  return e instanceof Error ? `${e.name} ${e.message}` : `${typeof e} ${String(e)}`;
}

function plain(write) {
  try {
    return write();
  } catch (e) {
    return String(e);
  }
}

function asUnknown(write) {
  try {
    return write();
  } catch (e) {
    return `${kind(e)} ${e === now}`;
  }
}

const writers = [
  ["method", () => JSON.stringify(new Holder())],
  ["member", () => JSON.stringify(own)],
  ["inside", () => JSON.stringify({ a: [1, new Holder()] })],
  ["getter", () => JSON.stringify(getter)],
  ["replacer", () => JSON.stringify(new Holder(), (_key, v) => v)],
  ["any", () => JSON.stringify([new Holder(), own])],
];

for (const v of values) {
  now = v;
  for (const [name, write] of writers) {
    console.log(name, plain(write), "|", asUnknown(write));
  }
}

// Nothing is left of an error: the next text is whole.
console.log(JSON.stringify({ a: [1, "b"], c: null }));
