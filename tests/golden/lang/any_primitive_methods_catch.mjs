// The `TypeError` of an object whose `valueOf()` and `toString()` both return objects goes to the
// `catch` around the operator, or the `in` with it as the key (#5441); a method that returns a
// primitive ends the search in the hint's order.
const s = Symbol("s");

class Bad {
  toString() {
    return {};
  }
  valueOf() {
    return {};
  }
}

class Text {
  toString() {
    return "7";
  }
  valueOf() {
    return {};
  }
}

class Value {
  toString() {
    return () => 1;
  }
  valueOf() {
    return 7;
  }
}

class OnlyValue {
  valueOf() {
    return [];
  }
}

const r = { "7": 1 };

function test(label, run) {
  console.log(label, run());
}

function each(k) {
  test("in", () => {
    try {
      return k in r;
    } catch (e) {
      return "caught " + (e).message;
    }
  });
  test("plus", () => {
    try {
      return k + 1;
    } catch (e) {
      return "caught " + (e).message;
    }
  });
  test("times", () => {
    try {
      return k * 2;
    } catch (e) {
      return "caught " + (e).message;
    }
  });
  test("less", () => {
    try {
      return k < 8;
    } catch (e) {
      return "caught " + (e).message;
    }
  });
  test("equal", () => {
    try {
      return k == 7;
    } catch (e) {
      return "caught " + (e).message;
    }
  });
}

each(new Bad());
each(new Text());
each(new Value());
each(new OnlyValue());
console.log((s) in r);
