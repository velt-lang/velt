// Node twin of key_order_spread_field_tried.velt.

function add(p, q) {
  return { ...p, ...q, a: 1 };
}

function pick(f) {
  return f(1);
}

function three(f) {
  return f(2);
}

class Field {
  v = pick((n) => JSON.stringify(add({ a: n, b: n }, { w: 1, t: 2 })));
}
console.log(new Field().v);

class Twice {
  v = three((n) => JSON.stringify(add({ a: n, c: n }, { w: 3, t: 4 })));
}
console.log(new Twice().v);

class Static {
  static v = three((n) => JSON.stringify(add({ a: n, d: n }, { w: 5, t: 6 })));
}
console.log(Static.v);

function given(v = three((n) => JSON.stringify(add({ a: n, e: n }, { w: 7, t: 8 })))) {
  return v;
}
console.log(given());

class Nested {
  v = pick((n) =>
    three((m) => JSON.stringify(add({ a: n, f: m }, { w: 9, t: 10 }))),
  );
}
console.log(new Nested().v);

// What a function made in the trial returns is known only once its body is checked.
function made(n) {
  return add({ a: n, g: n }, { w: 11, t: 12 });
}
class Called {
  v = three((n) => JSON.stringify(made(n)));
}
console.log(new Called().v);
