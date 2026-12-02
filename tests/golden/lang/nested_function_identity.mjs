// The Node twin of tests/golden/lang/nested_function_identity.velt (the same program without its
// types).
function outer() {
  function inner() {
    return 1;
  }
  return inner;
}
function many() {
  function a() {
    return 2;
  }
  const xs = [a, a];
  return xs[0] === xs[1];
}
function viaCall() {
  function b() {
    return 3;
  }
  function dbl(x) {
    return x * 2;
  }
  return b() + b() + [1, 2].map(dbl)[1];
}
function later() {
  return c;
  function c() {
    return 4;
  }
}
function obj() {
  function d() {
    return 5;
  }
  return { d };
}
function top() {
  return 6;
}
function gen() {
  function* g() {
    yield 7;
  }
  return g;
}
function asy() {
  async function a() {
    return 8;
  }
  return a;
}
class K {
  m() {
    function h() {
      return 9;
    }
    return h;
  }
}
function gn(x) {
  function id() {
    return 10;
  }
  return id;
}
function rec() {
  function fact(n) {
    return n <= 1 ? 1 : n * fact(n - 1);
  }
  return fact;
}
function main() {
  console.log(outer() === outer(), outer().name, gen().name);
  function local() {
    return 11;
  }
  const h = local;
  console.log(local.name, h.name, h === local);
  const f = outer();
  console.log(f === f, f());
  console.log(many(), viaCall());
  console.log(later() === later(), later()());
  console.log(obj().d === obj().d, obj().d());
  console.log(top === top);
  console.log(gen()().next().value, gen() === gen());
  const k = new K();
  console.log(k.m() === k.m(), k.m()());
  console.log(gn(1) === gn(2), gn("a")());
  console.log(rec()(5), rec() === rec());
  asy()().then((v) => console.log(v, asy() === asy()));
}
main();
