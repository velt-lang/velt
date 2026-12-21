// Node twin of json_key_order_observed.velt.

function show(x) {
  console.log(x);
}

function viaShow(x) {
  show(x);
}

function viaClosure(x) {
  const f = () => show(x);
  f();
}

function main() {
  console.log("keys", Object.keys(JSON.parse('{"b0":1,"a0":2}')).join(","));
  const forIn = [];
  for (const k in JSON.parse('{"b1":1,"a1":2}')) {
    forIn.push(k);
  }
  console.log("for-in", forIn.join(","));
  const s = JSON.parse('{"b2":1,"a2":2}');
  console.log("spread", Object.keys({ ...s, c: 3 }).join(","));
  console.log("stringify", JSON.stringify(JSON.parse('{"b3":1,"a3":2}')));
  console.log(JSON.parse('{"b4":1,"a4":2}'));
  const any = JSON.parse('{"b5":1,"a5":2}');
  console.log("any", Object.keys(any).join(","));
  show(JSON.parse('{"b6":1,"a6":2}'));
  viaShow(JSON.parse('{"b7":1,"a7":2}'));
  viaClosure(JSON.parse('{"b8":1,"a8":2}'));
  console.log([JSON.parse('{"b9":1,"a9":2}')]);
  console.log("clone", JSON.stringify(structuredClone(JSON.parse('{"b10":1,"a10":2}'))));
  console.log(`template ${JSON.stringify(JSON.parse('{"b11":1,"a11":2}'))}`);
  console.log(JSON.parse('{"n":5,"inner":{"ib":1,"ia":2}}'));
  const u = JSON.parse('{"ub":1,"ua":2}');
  console.log("fields", u.ua, u.ub);
}

main();
