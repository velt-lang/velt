// check: no leaks
// A truthiness test rules the members `false` and `""` out of a union with `null` and `undefined`
// too, and `length` reads from a union of strings and arrays (#5365).
type Falsy = null | undefined | false | "";

function a(k: string | (readonly number[])): number {
  return k.length;
}

function b(k: string | (readonly number[]) | false): number {
  return k ? k.length : -1;
}

function c(k: string | (readonly number[]) | null | undefined): number {
  return k ? k.length : -1;
}

function d(k: string | (readonly number[]) | ""): number {
  return k ? k.length : -1;
}

function e(k: string | number[] | Falsy): number {
  if (!k) {
    return -1;
  }
  return k.length;
}

function g(k: string | number[] | Falsy): string {
  return k ? (typeof k === "string" ? k.toUpperCase() : k.join("-")) : String(k);
}

function h(o: { k?: string | number[] | Falsy }): number {
  return o.k ? o.k.length : -1;
}

function i(k: number | 0 | false | { v: number } | null): number {
  return k ? (typeof k === "number" ? k : k.v) : -1;
}

function j(k: string[] | Falsy): number {
  return k ? k.length : -1;
}

function l(k: string | Falsy): number {
  return k ? k.length : -1;
}

function n(k: string | (readonly number[]) | Falsy): string {
  return String(k && k.length);
}

function o(k: string | number[] | Falsy): string | number[] {
  return k || "dflt";
}

function p(k: string | (readonly number[]) | Falsy): number {
  while (k) {
    return k.length;
  }
  return -1;
}

function parts(k: number): string | number[] {
  return k ? "text " + k : [1, 2, 3];
}

console.log(parts(0).length, parts(1).length, (parts(0) || "x").length);
console.log(
  a("ab"),
  a([1]),
  b("ab"),
  b(false),
  b([]),
  c(null),
  c("x"),
  c(undefined),
  d(""),
  d("s"),
  d([1]),
  e(""),
  e(false),
  e("q"),
  e([1, 2]),
);
console.log(
  g("a"),
  g([1, 2]),
  g(null),
  g(false),
  g(""),
  g(undefined),
  h({}),
  h({ k: false }),
  h({ k: "abc" }),
  h({ k: [1] }),
  i(0),
  i(3),
  i({ v: 4 }),
  i(false),
  i(null),
);
console.log(
  j(["a"]),
  j(false),
  j(""),
  l("ab"),
  l(""),
  l(null),
  n("ab"),
  n(null),
  n(false),
  n(""),
  n(undefined),
  n([1, 2, 3]),
  o(""),
  o([1]),
  o(null),
  p("abc"),
  p(false),
);

class Named {
  n = 4;
}

// `a && b` is `a` only where `a` is falsy: no object or array.
function lengthOr(v: string | number[] | null): string | number | null {
  return v && v.length;
}

function memberOr(v: Named | string | undefined): string | number | undefined {
  return v && (typeof v === "string" ? v.length : v.n);
}

function bigOr(v: bigint | number[] | null): bigint | number | null {
  return v && 3;
}

function nullOr(v: Named | number[] | null): number | null {
  return v && 3;
}

console.log(lengthOr(""), lengthOr("ab"), lengthOr([1]), lengthOr(null));
console.log(memberOr(undefined), memberOr(""), memberOr("abc"), memberOr(new Named()));
console.log(bigOr(BigInt(0)), bigOr(BigInt(1)), bigOr([1]), bigOr(null), nullOr(null), nullOr([]));
