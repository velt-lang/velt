// `x || a` with `a: any` in another module's constants, functions and classes (#5458).
const s = "";
const z = 0;
const t = { nm: "nm", n: 2, x: 1, xs: [3, 1, 2], o: { k: 1 } };
const nx = [null, [1]][0];
                       
const nk = [null, { k: 2 }][0];

function str(x) {
  return x + "!";
}

function strs(x) {
  return x.length;
}

function obj(x) {
  return x.a;
}

const list = ["a", "b", "c"];
import {
  mapped,
  at,
  name,
  num,
  list as l2,
  doubled,
  pick,
  pickX,
  arrow,
  cfg,
  K as KK,
} from "./_or_any_lib.mjs";
console.log(
  mapped,
  at,
  str(name),
  name.length,
  num,
  l2.length,
  doubled,
  str(pick(t)),
  pickX(t),
  arrow(t).length,
  obj({ a: cfg.name }),
  cfg.n,
  new KK().f.length,
  new KK().m().length,
);
switch (name) {
  case "nm":
    console.log("m");
}
console.log(l2.map((x) => x + 1));
