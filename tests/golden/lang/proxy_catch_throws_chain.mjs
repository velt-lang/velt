// Node twin of proxy_catch_throws_chain.velt.
class Denied extends Error {
}
function guarded(u) {
  return new Proxy(u, {
    get(t, k) {
      if (k === "age") {
        throw new Denied("no age");
      }
      return Reflect.get(t, k);
    }
  });
}
function age(u) {
  try {
    return "age " + u.age;
  } catch (e) {
    return "denied " + (e instanceof Denied);
  }
}
function strict(p, take) {
  return take(p);
}
function pick(a, b) {
  return b ?? a.later();
}
const engine = {
  read(f) {
    return cell1(f);
  }
};
function cell1(f) {
  let next = (key, n0, n1) => f(key, n0);
  return cell2(next);
}
function cell2(f) {
  let next = (key, n0, n1, n2) => f(key, n0, n1);
  return cell3(next);
}
function cell3(f) {
  let run = null;
  run ??= f("k", 1, 1, 1);
  return run;
}
function use(given) {
  let load = typeof given === "function" ? given : void 0;
  load ??= fallback;
  return engine.read(load);
}
const fallback = (key, n) => key.later(n);
function held(a) {
  return { run: () => a.later() };
}
async function main() {
  console.log(age({ name: "Ada", age: 36 }), age(guarded({ name: "Bo", age: 1 })));
  const api = {
    later() {
      return Promise.reject(new Error("later"));
    }
  };
  try {
    console.log(await pick(api, null));
  } catch (e) {
    console.log("caught", e.message);
  }
  console.log(await use(async () => 7));
  try {
    console.log(await held(api).run());
  } catch (e) {
    console.log("caught", e.message);
  }
  console.log(strict(Promise.resolve(1), (p) => typeof p));
}
main();
