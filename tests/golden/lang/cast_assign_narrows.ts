// check: no leaks
// Assigning a value cast to `T` narrows a `T | null` variable or field to `T`, as a value of type
// `T` does (#5301); a cast to a type that may be `null` narrows nothing.
type R = Record<string, number[]>;

class A {
  v = 1;
}

class B extends A {
  w = 2;
}

const any = (x: unknown): any => x;

function collect(names: string[]): number {
  let named: R | null = null;
  for (const n of names) {
    if (named === null) {
      named = Object.create(null) as R;
    }
    (named[n] ?? (named[n] = [])).push(1);
  }
  return named === null ? 0 : Object.keys(named).length;
}

function a(): number {
  let n: R | null = null;
  n = Object.create(null) as R;
  n["a"] = [1];
  return n["a"].length;
}

function b(): number {
  let x: A | null = null;
  x = any(new A()) as A;
  return x.v;
}

function c(): number {
  let x: A | undefined;
  x = any(new A());
  return x!.v;
}

function e(): string {
  let x: string | number | null = null;
  x = any("s") as string;
  return x.toUpperCase();
}

function f(): number {
  let x: A | null = null;
  if (x === null) {
    x = any(new B()) as B;
  }
  return x.v;
}

class H {
  p: A | null = null;
  q?: number[];
  go(): number {
    this.p = any(new A()) as A;
    this.q = any([1]) as number[];
    return this.p.v + this.q.length;
  }
}

function g(): number {
  let x: A | null = null;
  const s = () => {
    x = any(new A()) as A;
    return x.v;
  };
  return s();
}

function h(): number {
  let x: A | null | undefined;
  x = any(new A()) as A;
  return x.v;
}

function i(): string {
  let x: A | null = new A();
  x = any(null) as A | null;
  return x === null ? "null" : "there";
}

function j(o: { p: R | null }): number {
  if (!o.p) {
    o.p = Object.create(null) as R;
  }
  o.p["z"] = [1, 2];
  return o.p["z"].length;
}

async function k(): Promise<number> {
  let x: A | null = null;
  x = (await Promise.resolve(any(new A()))) as A;
  return x.v;
}

function l(): number {
  let x: unknown[] | null = null;
  x ??= any([1, 2]) as unknown[];
  return x.length;
}

console.log(
  collect(["a", "b", "a"]),
  a(),
  b(),
  c(),
  e(),
  f(),
  new H().go(),
  g(),
  h(),
  i(),
  j({ p: null }),
  l(),
);
k().then((v) => console.log(v));

function union(k: number): string {
  let u: string | number | boolean | null = null;
  u = any(k ? "s" : 2) as (string | number);
  const n: string | number = u;
  let three: string | null | undefined;
  three = any(k ? "t" : null) as string | null;
  const m: string | null = three;
  let whole: string | number = 5;
  whole = "7" as (string | number);
  return `${n} ${m} ${typeof whole === "number" ? "number" : whole.length}`;
}

console.log(union(0), union(1));

// A method or a closure clears what the cast set: a read that takes a `null` gives it, as in
// JavaScript.
class Cleared {
  v: string | null = null;
  reset(): void {
    this.v = null;
  }
  go(x: unknown): string {
    this.v = x as string;
    const before = this.v.length;
    this.reset();
    const copy = this.v;
    return `${before} ${this.v} ${String(this.v)} ${JSON.stringify({ v: this.v })} ${copy} ${typeof this.v}`;
  }
  // The same after a join.
  fill(x: unknown): string {
    if (!this.v) {
      this.v = x as string;
    }
    const before = this.v.length;
    this.reset();
    return `${before} ${[this.v].length} ` + this.v + (this.v ?? " none");
  }
}

function same<T>(v: T): T {
  return v;
}

function closure(x: unknown): string {
  let v: string | undefined;
  const clear = (): void => {
    v = undefined;
  };
  v = x as string;
  const before = v.length;
  clear();
  return `${before} ${v} ` + String(v) + ` ${same(v)} ` + (v === undefined);
}

async function later(x: unknown): Promise<string> {
  let c: string | null = null;
  const clear = async (): Promise<void> => {
    await null;
    c = null;
  };
  const p = clear();
  c = x as string;
  await p;
  return "c is " + c;
}

function byCase(x: unknown): string {
  let v: string | null = null;
  v = x as string;
  switch (v) {
    case null:
      return "null";
    case "a":
      return "is a";
    default:
      return `other ${v.length}`;
  }
}

console.log(new Cleared().go("abc"), new Cleared().fill("abcd"));
console.log(closure("abc"), byCase("a"), byCase("bcd"));
later("abc").then((s) => console.log(s));
