// The error of a built-in method called through `any` with an argument it doesn't take reaches the
// `catch` around the call, with Node's message: a callback that is no function, a comparison of
// `sort`, a regular expression a string's method refuses, and a bigint's radix (#7452).
const list = [3, 1, 2];
const none = [];
const map = new Map([["a", 1]]);
const set = new Set([1]);
const text = "abcabc";
const big = BigInt(255);
const once = /b/;
const all = /b/g;

function said(name, e) {
  console.log(name, e.name + ":", e.message);
}

const bad = [1, "s", true, null, undefined, { a: 1 }, [1], BigInt(5), Symbol("q")];
for (const f of bad) {
  try {
    list.forEach(f);
  } catch (e) {
    said("forEach", e);
  }
}
try {
  list.forEach();
} catch (e) {
  said("no callback", e);
}
try {
  list.map(1);
} catch (e) {
  said("map", e);
}
try {
  list.flatMap(1);
} catch (e) {
  said("flatMap", e);
}
try {
  list.findLastIndex("s");
} catch (e) {
  said("findLastIndex", e);
}
try {
  none.reduce(1);
} catch (e) {
  said("reduce", e);
}
try {
  none.reduce((a, b) => a);
} catch (e) {
  said("reduce", e);
}
try {
  list.sort(1);
} catch (e) {
  said("sort", e);
}
try {
  map.forEach(1);
} catch (e) {
  said("a map's", e);
}
try {
  set.forEach({});
} catch (e) {
  said("a set's", e);
}
try {
  text.matchAll(once);
} catch (e) {
  said("matchAll", e);
}
try {
  text.replaceAll(once, "x");
} catch (e) {
  said("replaceAll", e);
}
try {
  text.includes(all);
} catch (e) {
  said("includes", e);
}
try {
  text.startsWith(once);
} catch (e) {
  said("startsWith", e);
}
for (const radix of [1, 37, 99, "x"]) {
  try {
    console.log(big.toString(radix));
  } catch (e) {
    said("a bigint's", e);
  }
}

// What the methods take is as it was, evaluated once.
let asked = 0;
const add = () => {
  asked++;
  return (a, b) => a - b;
};
class Own {
  forEach(n) {
    return `own ${n}`;
  }
  sort(n) {
    return `own ${n}`;
  }
}
const own = new Own();
try {
  console.log(list.sort(add()).join(), list.sort().join(), asked);
  console.log(list.map((x) => x * 2).join(), own.forEach(1), own.sort(2));
  console.log(text.replaceAll(all, "x"), text.replaceAll("b", "y"), [...text.matchAll(all)].length);
  console.log(text.includes("ca"), list.includes(3), big.toString(16), big.toString(undefined));
  map.forEach((v, k) => console.log(k, v));
} catch (e) {
  said("never", e);
}
