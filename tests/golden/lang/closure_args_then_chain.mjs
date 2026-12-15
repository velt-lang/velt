// The Node twin of tests/golden/lang/closure_args_then_chain.velt (the same program without its
// types).
"use strict";
class Log {
  items = [];
  add(s) {
    this.items.push(s);
  }
}

function later(v) {
  return Promise.resolve(v);
}

async function main() {
  const order = [];
  const log = new Log();
  const a = later(1)
    .then((v) => order.push("a" + v))
    .then(() => order.push("a2"));
  const b = later(2)
    .then((v) => {
      log.add("b" + v);
    })
    .then(() => {
      log.add("b" + log.items.length);
    });
  const c = later(3).then(
    (v) => order.push("c" + v),
    () => order.push("c failed"),
  );
  await a;
  await b;
  await c;
  console.log(order.join(" "), log.items.join(" "));
}

main();
