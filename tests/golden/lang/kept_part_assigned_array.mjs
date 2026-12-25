let count = 0;
function text() {
  count += 1;
  return "text " + count;
}
function byIf(w) {
  let p = [[text()], [text()]];
  const m = p[1];
  if (w) {
    p = [[text()], [text()]];
  }
  return m[0];
}
function byElse(p, w) {
  const m = p[1];
  if (w) {
    count += 1;
  }
  else {
    p = [[text()], [text()]];
  }
  p = [[text()], [text()]];
  return m[0] + p[0][0];
}
function byLoop(n) {
  let p = [[text()], [text()]];
  const m = p[1];
  for (let i = 0; i < n; i++) {
    p = [[text()], [text()]];
  }
  return m[0] + p[0][0];
}
function byWhile(p, n) {
  const m = p[1];
  while (n > 0) {
    n -= 1;
    if (n === 2)
      continue;
    p = [[text()], [text()]];
    if (n === 1)
      break;
  }
  return m[0];
}
function byList(texts) {
  let p = [[text()], [text()]];
  const kept = [p[1]];
  for (const t of texts) {
    p = [[t], [text()]];
  }
  return kept[0][0] + p[0][0];
}
function bySwitch(n) {
  let p = [[text()], [text()]];
  const m = p[1];
  switch (n) {
    case 1:
      p = [[text()], [text()]];
      break;
    case 2:
      p = [[text()], [text()]];
      p = [[text()], [text()]];
  }
  return m[0];
}
function byTry(w) {
  let p = [[text()], [text()]];
  const m = p[1];
  try {
    p = [[text()], [text()]];
    if (w)
      throw new Error("no");
    p = [[text()], [text()]];
  }
  catch {
    p = [[text()], [text()]];
  }
  finally {
    if (w)
      p = [[text()], [text()]];
  }
  return m[0];
}
function byCatch(w) {
  let p = [[text()], [text()]];
  const m = p[1];
  try {
    if (w)
      throw new Error("no");
  }
  catch {
    p = [[text()], [text()]];
  }
  return m[0];
}
function byOperators(w) {
  let p = [[text()], [text()]];
  const m = p[1];
  const n = w ? (p = [[text()], [text()]]).length : 0;
  const o = !w && (p = [[text()], [text()]]).length;
  return m[0] + (n === o);
}
function byClosure(w) {
  let p = [[text()], [text()]];
  const m = p[1];
  const next = () => {
    p = [[text()], [text()]];
  };
  if (w)
    next();
  next();
  return m[0] + p[0][0];
}
function byCallback(texts) {
  let p = [[text()], [text()]];
  const m = p[1];
  texts.forEach((t) => {
    p = [[t], [text()]];
  });
  return m[0];
}
async function later(x) {
  await null;
  return x;
}
async function byAwait(w) {
  let p = [[text()], [text()]];
  const m = p[1];
  if (w)
    p = await later([[text()], [text()]]);
  await null;
  for (let i = 0; i < 2; i++)
    p = await later([[text()], [text()]]);
  return m[0];
}
function* byYield(w) {
  let p = [[text()], [text()]];
  const m = p[1];
  yield m[0];
  if (w)
    p = [[text()], [text()]];
  yield m[0];
  for (let i = 0; i < 2; i++)
    p = [[text()], [text()]];
  yield m[0];
}
for (const w of [true, false]) {
  console.log(byIf(w), byElse([[text()], [text()]], w), byTry(w), byCatch(w));
  console.log(byOperators(w), byClosure(w), await byAwait(w), [...byYield(w)].join());
  for (const x of byYield(w)) {
    console.log(x);
    break;
  }
}
for (let n = 0; n < 4; n++) {
  console.log(byLoop(n), byWhile([[text()], [text()]], n), bySwitch(n));
}
console.log(byList([text(), text()]), byList([]), byCallback([text(), text()]), byCallback([]));
