function walk(o) {
  const ks = [];
  for (const k in o) {
    if (k == "t") {
      break;
    }
    ks.push(k);
  }
  return ks.join(",");
}

function ix(i) {
  return i == 0 ? { b: 1, "1": 2, a: 3, "0": 4 } : { a: 5, "0": 6, b: 7, "1": 8 };
}

function odd(i) {
  return i == 0 ? { "": 1, "é": 2, "日本": 3, z: 4 } : { z: 5, "日本": 6, "": 7, "é": 8 };
}

function many(i) {
  if (i == 0) {
    return { t: 1, q: 2 };
  }
  if (i == 1) {
    return { s: 1, t: 2, p: 3, q: 4 };
  }
  return { r: 1, q: 2, t: 3 };
}

function full(i) {
  if (i == 0) {
    return {
      k0: 0, k1: 1, k2: 2, k3: 3, k4: 4, k5: 5, k6: 6, k7: 7,
      k8: 8, k9: 9, k10: 10, k11: 11, k12: 12, k13: 13, k14: 14,
    };
  }
  return {
    k14: 14, k13: 13, k12: 12, k11: 11, k10: 10, k9: 9, k8: 8, k7: 7,
    k6: 6, k5: 5, k4: 4, k3: 3, k2: 2, k1: 1, k0: 0,
  };
}

for (let i = 0; i < 2; i++) {
  const x = ix(i);
  const ks = [];
  for (const k in x) {
    ks.push(k);
  }
  console.log(Object.keys(x).join(","), ks.join(","));
  const o = odd(i);
  const os = Object.keys(o);
  console.log(os.length, JSON.stringify(os), os.map((k) => k.length).join(","));
  console.log(os.indexOf("日本"), os.includes(""), os[0] == "" || os[0] == "z");
}
for (let i = 0; i < 3; i++) {
  const m = many(i);
  console.log(Object.keys(m).join(","), walk(m));
  m.p = 9;
  console.log(Object.keys(m).join(","));
  delete m.r;
  const ks = Object.keys(m);
  ks.push("extra");
  ks.unshift("first");
  ks.sort();
  console.log(ks.join(","), ks.length);
}
for (let i = 0; i < 2; i++) {
  const f = full(i);
  const ks = Object.keys(f);
  console.log(ks.length, ks[0], ks[14], ks.join(""));
  let n = 0;
  for (const k in f) {
    n += k.length;
  }
  console.log(n);
}
