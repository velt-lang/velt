// The Node twin of tests/golden/lang/any_await_call_kinds.velt (the same program without its types).
class Base {
  held = async (...xs)=>"held " + xs.length;
  async m(a, b = 7) {
    return `base ${a} ${b}`;
  }
  plain(...xs) {
    return xs.length;
  }
}
class Derived extends Base {
  async m(a, b = 8) {
    return "derived " + await super.m(a, b);
  }
}
async function add(a, b = 2) {
  await null;
  return `add ${a + b}`;
}
function traps(limit) {
  return new Proxy(add, {
    apply (t, self, args) {
      if (args.length > limit) throw new Error("args " + args.length);
      return t(...args);
    }
  });
}
function getter(limit) {
  const target = {
    run: add,
    many: async (...xs)=>xs.length
  };
  return new Proxy(target, {
    get (t, k) {
      if (String(k).length > limit) throw new Error("get " + String(k));
      return t[k];
    }
  });
}
const plain = add;
const rest = async (...xs)=>`rest ${xs.length} ${xs.join()}`;
const none = async ()=>"none";
const sync = (a, b)=>`sync ${a} ${b}`;
const base = new Base();
const derived = new Derived();
const literal = {
  f: add,
  n: 5,
  async own (a) {
    return this.n + a;
  }
};
const optional = {
  f: async (n, m)=>`optional ${n} ${m}`
};
const opt = optional;
const fns = [
  add,
  rest
];
const list = fns;
const px = traps(1);
const holder = {
  p: px
};
const gx = getter(3);
const xs = [
  1,
  2,
  3
];
async function outside() {
  console.log(await plain(1), await plain(1, 1), await plain(1, 1, 1));
  console.log(await rest(), await rest(1), await rest(1, "b"));
  console.log(await none(), await none(1), await sync(1), await sync(1, 2));
  console.log(await base.m(1), await base.m(1, 1), await base.held(), await base.held(1, 2));
  console.log(await base.plain(), await base.plain(1, 2), await derived.m(1), await derived.m(1, 1));
  console.log(await literal.f(1), await literal.own(1), await opt.f(1), await opt.f(1, 2));
  console.log(await list[0](1), await list[1](1, 2), await list["1"](3));
  console.log(await px(5), await holder.p(5), await gx.run(5), await gx.run(5, 5));
  console.log(await "abc".at(1), await literal.n.toFixed(1), await list.slice(1).length);
}
async function inside() {
  try {
    console.log(await plain(1), await plain(1, 1), await plain(1, 1, 1));
    console.log(await rest(), await rest(1), await rest(1, "b"));
    console.log(await none(), await none(1), await sync(1), await sync(1, 2));
    console.log(await base.m(1), await base.m(1, 1), await base.held(), await base.held(1, 2));
    console.log(await base.plain(), await base.plain(1, 2), await derived.m(1), await derived.m(1, 1));
    console.log(await literal.f(1), await literal.own(1), await opt.f(1), await opt.f(1, 2));
    console.log(await list[0](1), await list[1](1, 2), await list["1"](3));
    console.log(await px(5), await holder.p(5), await gx.run(5), await gx.run(5, 5));
  } catch (e) {
    console.log("not reached " + String(e));
  }
  try {
    console.log(await px(1, 2));
  } catch (e) {
    console.log("caught " + String(e));
  }
  try {
    console.log(await gx.many(1));
  } catch (e) {
    console.log("caught " + String(e));
  }
}
async function spreadOutside() {
  console.log(await rest(...xs), await rest(0, ...xs));
}
async function spreadInside() {
  try {
    console.log(await rest(...xs), await rest(0, ...xs));
    console.log(await holder.p(...xs));
  } catch (e) {
    console.log("caught " + String(e));
  }
}
async function main() {
  await outside();
  await inside();
  await spreadOutside();
  await spreadInside();
  try {
    console.log(await px(3), await holder.p(4), await gx.run(1));
    console.log(await px(1, 2, 3));
  } catch (e) {
    console.log("caught " + String(e));
  }
}
main();
