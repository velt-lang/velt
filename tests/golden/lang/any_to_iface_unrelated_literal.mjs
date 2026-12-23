// A class or a plain object held as `any` and cast to an interface, a part of whose field the
// program writes, next to literals with an accessor of that name that never become it.
class Counter {
  value = { k: 1 };
  get() {
    return this.value.k;
  }
}
function bump(b) {
  b.value.k++;
  return b.get();
}
const held = new Counter();
console.log(bump(held));
function plain() {
  const value = { k: 5 };
  return { value, get: () => value.k };
}
console.log(bump(plain()));
function signal(init) {
  let v = init;
  return {
    get value() {
      return v;
    },
    set value(x) {
      v = x;
    },
    get() {
      return 1;
    },
  };
}
function fixed(init) {
  return {
    get value() {
      return init;
    },
    get() {
      return 2;
    },
  };
}
const s = signal(3);
s.value = 4;
console.log(s.value, fixed("f").value);
