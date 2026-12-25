function un(a) {
  return a;
}
function box(x) {
  return x;
}
console.log(
  un({
    k: 5,
  }).k,
);
const held = box({
  r: {
    p: 1,
  },
});
held.r = {
  q: 2,
  z: 3,
};
console.log(held.r.q, Object.keys(held.r));
const text = un;
console.log(
  text({
    s: "x",
  }).s,
);
function list(a) {
  return un(a);
}
console.log(
  list([
    {
      a: 1,
    },
    {
      a: 2,
    },
  ]).map((r) => r.a),
);
class Repo {
  load(a) {
    return a;
  }
}
class Mid extends Repo {}
class Leaf extends Mid {}
class Leaf2 extends Leaf {}
console.log(
  new Leaf2().load({
    data: {
      j: 7,
    },
  }).data.j,
);
class Plain {
  to(a) {
    return a;
  }
}
const conv = new Plain();
console.log(
  conv.to({
    w: 8,
  }).w,
);
class Config {
  env = {
    a: "1",
  };
}
class Store {
  s;
  constructor(s) {
    this.s = s;
  }
  get raw() {
    return this.s;
  }
  state() {
    return this.s;
  }
}
const store = new Store(new Config());
store.raw.env = {
  b: "2",
};
console.log(store.state().env.b, Object.keys(store.state().env));
class Sink {
  got = 0;
  put(m) {
    this.got = m.n;
  }
}
function call(x) {
  const a = x;
  a.put({
    n: 6,
  });
  return a.got;
}
console.log(call(new Sink()));
const part = un(
  box({
    kind: "a",
    m: {
      q: 1,
    },
  }),
);
if (part.kind === "a") {
  console.log(part.m.q);
}
function* each(x) {
  yield x;
}
for (const r of each({
  t: "u",
})) {
  console.log(r.t);
}
async function later(x) {
  await null;
  return x;
}
console.log(
  (
    await later({
      z: 4,
    })
  ).z,
);
const other = (a) => a;
console.log(
  other({
    k: 2,
  }).k,
);
class Animal {
  name = "x";
}
class Dog extends Animal {
  env = {
    a: "1",
  };
}
const dog = new Dog();
const pet = dog;
box(pet).env = {
  b: "2",
};
console.log(dog.env.b, Object.keys(dog.env));
class Page {
  meta = {};
  title() {
    return "page";
  }
}
const page = new Page();
const named = page;
box(named).meta = {
  n: 7,
};
console.log(page.meta.n, named.title());
class Base {
  v;
  constructor(v) {
    this.v = v;
  }
  raw() {
    return this;
  }
}
class Conf extends Base {
  env = {
    a: "1",
  };
}
const conf = new Conf(3);
conf.raw().env = {
  b: "4",
};
console.log(conf.v, conf.env.b);
class Node0 {
  raw() {
    return this;
  }
}
class Leaf0 extends Node0 {
  attrs = {};
}
const leaf = new Leaf0();
leaf.raw().attrs = {
  id: "l",
};
console.log(leaf.attrs.id);
class Failure extends Error {
  info = {
    a: 1,
  };
}
const failure = new Failure("f");
const error = failure;
box(error).info = {
  b: 5,
};
console.log(failure.info.b, failure.message);
