function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = { check, show: () => "shown" };
function helper(x) {
  return table.check(x);
}
function str(x) {
  if (x > 10) throw "big " + x;
  return helper(x);
}
function viaStr(x) {
  return str(x);
}
function num(x) {
  if (x > 10) throw 42;
  return helper(x);
}
function viaNum(x) {
  return num(x);
}
function obj(x) {
  if (x > 10) throw { code: 5 };
  return helper(x);
}
function viaObj(x) {
  return obj(x);
}
function arr(x) {
  if (x > 10) throw [1, 2];
  return helper(x);
}
function viaArr(x) {
  return arr(x);
}
function both(x) {
  if (x > 20) throw "str";
  if (x > 10) throw new RangeError("big");
  return helper(x);
}
function viaBoth(x) {
  return both(x);
}
class S {
  get(x) {
    return str(x);
  }
}
const s = new S();
const f = (x) => str(x);

console.log(viaStr(1), viaNum(1), viaObj(1), viaArr(1), viaBoth(1), s.get(1), f(1));
try {
  viaStr(11);
} catch (e) {
  console.log("string", e);
}
try {
  viaNum(11);
} catch (e) {
  console.log("number", e);
}
try {
  viaObj(11);
} catch (e) {
  console.log("object", e.code);
}
try {
  viaArr(11);
} catch (e) {
  console.log("array", e.length);
}
for (const x of [11, 21]) {
  try {
    viaBoth(x);
  } catch (e) {
    console.log("union", `${e}`);
  }
}
try {
  s.get(11);
} catch (e) {
  console.log("bound", e);
}
try {
  f(11);
} catch (e) {
  console.log("function type", e);
}
