// Node twin of tests/golden/lang/any_generator_return_throw.velt.
class Oops extends Error {}

class P {
  constructor(x) { this.x = x; }
}

class Bag {
  *items() {
    yield new P(1);
    yield new P(2);
  }
}

function* guarded() {
  try {
    yield 1;
    yield 2;
  } finally {
    console.log("cleanup");
  }
}

function* catches() {
  try {
    yield "first";
  } catch (e) {
    yield "handled " + e.message;
  }
}

function main() {
  const ps= new Bag().items();
  const got= [...ps];
  console.log(got.length, got[0].x, got[1].x);
  const g= guarded();
  console.log(g.next().value);
  console.log(g.return().done);
  console.log([...g]);
  const c= catches();
  console.log(c.next().value);
  console.log(c.throw(new Oops("x")).value);
  const c2= catches();
  try {
    c2.throw(new Oops("early"));
  } catch (e) {
    console.log("caught throw " + (e instanceof Oops) + " " + e.message);
  }
}

main();
