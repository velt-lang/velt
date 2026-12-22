// The `TypeError` of an `any` key that converts to no primitive (#5441) goes to the `catch` around
// the `in`, in a program without symbols.
class Bad {
  toString() {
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
test({ toString: () => "a" });
test(new Date(0));
