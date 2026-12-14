// A `toJSON` that throws, of several shapes (by key, inherited, of a generic class), reached by
// `JSON.stringify` with a replacer function: a `catch` in the calling function takes it (#4372).
class Boom {
  toJSON(key) {
    throw new Error("boom");
  }
}

class MyErr extends Error {}

class Base {
  toJSON() {
    if (Math.random() < 2) {
      throw new MyErr("base");
    }
    return 1;
  }
}

class Sub extends Base {
  x = 1;
}

class Box {
  v;
  constructor(v) {
    this.v = v;
  }
  toJSON(key) {
    if (key == "b") {
      throw new RangeError("box");
    }
    return this.v;
  }
}

function rep(k, v) {
  return v;
}

try {
  console.log(JSON.stringify({ z: 1, a: new Boom() }, rep));
} catch (e) {
  console.log(String(e));
}
try {
  console.log(JSON.stringify([new Sub()], rep));
} catch (e) {
  console.log(e instanceof MyErr, (e).message);
}
try {
  console.log(JSON.stringify(new Box        ("s"), rep, 2));
  console.log(JSON.stringify({ b: new Box        ("s") }, rep, 2));
} catch (e) {
  console.log(String(e));
}
