// A `catch` that hands its error on through a function it makes, in a function whose caller may not
// throw: the error of that caller is mended by the `catch` alone, though it is in another function.
const o = {
  f: () => {
    throw new RangeError("any");
  },
};

function soft() {
  try {
    o.f();
  } catch (e) {
    return "caught " + String(e);
  }
  return "-";
}

function val(data) {
  try {
    return data.items.length;
  } catch (e) {
    const fail = () => {
      throw e;
    };
    fail();
    return 0;
  }
}

function all() {
  return val({ items: [1, 2, 3] });
}

console.log(soft(), all());
