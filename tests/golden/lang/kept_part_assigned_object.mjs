let count = 0;
function text() {
  count += 1;
  return "text " + count;
}
function byIf(w) {
  let p = { s: text(), a: [text()] };
  const m = p.a;
  if (w) {
    p = { s: text(), a: [text()] };
  }
  return m[0];
}
function byElse(p, w) {
  const m = p.a;
  if (w) {
    count += 1;
  }
  else {
    p = { s: text(), a: [text()] };
  }
  p = { s: text(), a: [text()] };
  return m[0] + p.s;
}
function byLoop(n) {
  let p = { s: text(), a: [text()] };
  const m = p.a;
  for (let i = 0; i < n; i++) {
    p = { s: text(), a: [text()] };
  }
  return m[0] + p.s;
}
function byWhile(p, n) {
  const m = p.a;
  while (n > 0) {
    n -= 1;
    if (n === 2)
      continue;
    p = { s: text(), a: [text()] };
    if (n === 1)
      break;
  }
  return m[0];
}
function byList(texts) {
  let p = { s: text(), a: [text()] };
  const kept = [p.a];
  for (const t of texts) {
    p = { s: t, a: [text()] };
  }
  return kept[0][0] + p.s;
}
function bySwitch(n) {
  let p = { s: text(), a: [text()] };
  const m = p.a;
  switch (n) {
    case 1:
      p = { s: text(), a: [text()] };
      break;
    case 2:
      p = { s: text(), a: [text()] };
      p = { s: text(), a: [text()] };
  }
  return m[0];
}
function byTry(w) {
  let p = { s: text(), a: [text()] };
  const m = p.a;
  try {
    p = { s: text(), a: [text()] };
    if (w)
      throw new Error("no");
    p = { s: text(), a: [text()] };
  }
  catch {
    p = { s: text(), a: [text()] };
  }
  finally {
    if (w)
      p = { s: text(), a: [text()] };
  }
  return m[0];
}
function byCatch(w) {
  let p = { s: text(), a: [text()] };
  const m = p.a;
  try {
    if (w)
      throw new Error("no");
  }
  catch {
    p = { s: text(), a: [text()] };
  }
  return m[0];
}
function byOperators(w) {
  let p = { s: text(), a: [text()] };
  const m = p.a;
  const n = w ? (p = { s: text(), a: [text()] }).s.length : 0;
  const o = !w && (p = { s: text(), a: [text()] }).s.length;
  return m[0] + (n === o);
}
function byClosure(w) {
  let p = { s: text(), a: [text()] };
  const m = p.a;
  const next = () => {
    p = { s: text(), a: [text()] };
  };
  if (w)
    next();
  next();
  return m[0] + p.s;
}
function byCallback(texts) {
  let p = { s: text(), a: [text()] };
  const m = p.a;
  texts.forEach((t) => {
    p = { s: t, a: [text()] };
  });
  return m[0];
}
async function later(x) {
  await null;
  return x;
}
async function byAwait(w) {
  let p = { s: text(), a: [text()] };
  const m = p.a;
  if (w)
    p = await later({ s: text(), a: [text()] });
  await null;
  for (let i = 0; i < 2; i++)
    p = await later({ s: text(), a: [text()] });
  return m[0];
}
function* byYield(w) {
  let p = { s: text(), a: [text()] };
  const m = p.a;
  yield m[0];
  if (w)
    p = { s: text(), a: [text()] };
  yield m[0];
  for (let i = 0; i < 2; i++)
    p = { s: text(), a: [text()] };
  yield m[0];
}
for (const w of [true, false]) {
  console.log(byIf(w), byElse({ s: text(), a: [text()] }, w), byTry(w), byCatch(w));
  console.log(byOperators(w), byClosure(w), await byAwait(w), [...byYield(w)].join());
  for (const x of byYield(w)) {
    console.log(x);
    break;
  }
}
for (let n = 0; n < 4; n++) {
  console.log(byLoop(n), byWhile({ s: text(), a: [text()] }, n), bySwitch(n));
}
console.log(byList([text(), text()]), byList([]), byCallback([text(), text()]), byCallback([]));
