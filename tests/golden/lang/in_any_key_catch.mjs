// The `TypeError` of an `any` key that converts to no primitive (#5441) goes to the `catch` around
// the `in`, in a program with symbols.
const s = Symbol("s");

class Bad {
  [Symbol.toPrimitive](hint) {
    return {};
  }
}

const r = { a: 1 };

function test(k) {
  try {
    console.log(k in r);
  } catch (e) {
    console.log(e instanceof TypeError, e.message);
  }
}

test("a");
test(new Bad());
test(s);
test({ toString: () => "a" });
test(new Date(0));
