function next(): number { return ++count; }
let count = 0;
//--
type Rec = { id: number; tag: string; n?: number };
//--
type Shape = { kind: "a"; a: number } | { kind: "b"; b: string };
//--
class Bad extends Error {
  code: number;
  constructor(code: number, m: string) { super(m); this.name = "Bad"; this.code = code; }
}
//--
function log(...xs: unknown[]): void { console.log(...xs); }
//--
function show(x: unknown): string {
  if (x instanceof Bad) return `Bad ${x.code} ${x.message}`;
  if (x instanceof Error) return `${x.name}: ${x.message}`;
  if (x instanceof Map) return `Map(${x.size})`;
  if (x === undefined) return "undefined";
  return JSON.stringify(x);
}
//--
function id<T>(x: T): T { return x; }
//--
class Box<T> {
  constructor(public v: T) {}
  get(): T { return this.v; }
}
//--
function sleepMs(ms: number): Promise<void> { return new Promise((r) => setTimeout(r, ms)); }
//--
function later<T>(ms: number, v: T): Promise<T> { return new Promise<T>((r) => setTimeout(() => r(v), ms)); }
//--
function fail<T>(ms: number, e: Error): Promise<T> { return new Promise<T>((_, rej) => setTimeout(() => rej(e), ms)); }
//--
class Svc<T> {
  private cache: Promise<T> | undefined;
  private tries = 0;
  constructor(private v: T) {}
  async get(): Promise<T> { return this.v; }
  async slow(): Promise<T> { await sleepMs(3); return this.v; }
  async retry(): Promise<T> {
    for (;;) {
      try { return await this.flaky(); } catch (e) { log("svc", show(e)); if (this.tries > 3) throw e; }
    }
  }
  private async flaky(): Promise<T> { if (++this.tries < 3) throw new Error("try " + this.tries); return this.v; }
  cached(): Promise<T> { return (this.cache ??= this.slow()); }
}
//--
async function retry<T>(times: number, f: (n: number) => Promise<T>): Promise<T> {
  let last: unknown;
  for (let i = 0; i < times; i++) {
    try { return await f(i); } catch (e) { last = e; log("again", i, show(e)); }
  }
  throw last;
}
//--
async function* items<T>(xs: T[], ms: number): AsyncGenerator<T> {
  try {
    for (const x of xs) { await sleepMs(ms); yield x; }
  } finally { log("items done"); }
}
//--
async function* mapGen<T, U>(g: AsyncIterable<T>, f: (x: T) => U | Promise<U>): AsyncGenerator<U> {
  for await (const x of g) yield await f(x);
}
//--
async function* take<T>(g: AsyncIterable<T>, n: number): AsyncGenerator<T> {
  if (n <= 0) return;
  for await (const x of g) { yield x; if (--n <= 0) return; }
}
//--
async function collect<T>(g: AsyncIterable<T>): Promise<T[]> { const out: T[] = []; for await (const x of g) out.push(x); return out; }
//--
async function first<T>(g: AsyncIterable<T>, d: T): Promise<T> { for await (const x of g) return x; return d; }
//--
function wr<T>(v: T, ms: number): Promise<T> {
  const { promise, resolve, reject } = Promise.withResolvers<T>();
  setTimeout(() => resolve(v), ms);
  setTimeout(() => reject(new Error("late")), ms + 5);
  return promise;
}
//--
function withSignal<T>(ms: number, stop: number, v: T): Promise<T> {
  const c = new AbortController();
  setTimeout(() => c.abort(), stop);
  return (async () => {
    for (let i = 0; i < 4; i++) { await sleepMs(ms); if (i === 2) c.signal.throwIfAborted(); if (c.signal.aborted) break; }
    return v;
  })();
}
//--
function mk(id: number, tag: string, n?: number): Rec { return { id, tag, n }; }
//--
function mkA(a: number): Shape { return { kind: "a", a }; }
//--
function mkB(b: string): Shape { return { kind: "b", b }; }
//--
class Lazy<T> implements PromiseLike<T> {
  constructor(private v: T) {}
  then<A = T, B = never>(ok?: ((v: T) => A | PromiseLike<A>) | null, no?: ((e: unknown) => B | PromiseLike<B>) | null): Promise<A | B> {
    log("lazy then");
    return Promise.resolve(this.v).then(ok, no);
  }
}
//--
class Lock {
  private tail: Promise<void> = Promise.resolve();
  run<T>(f: () => Promise<T>): Promise<T> {
    const r = this.tail.then(f);
    this.tail = r.then(() => {}, () => {});
    return r;
  }
}
//--
async function pool<A, B>(xs: A[], n: number, f: (x: A, i: number) => Promise<B>): Promise<B[]> {
  const out = new Map<number, B>(); let at = 0;
  const work = async (): Promise<void> => { while (at < xs.length) { const i = at++; const x = xs[i] as A; const y = await f(x, i); out.set(i, y); } };
  const ws: Promise<void>[] = []; for (let k = 0; k < n; k++) ws.push(work());
  await Promise.all(ws); return xs.map((_, i) => out.get(i) as B);
}
//--
class Chan<T> {
  private items: T[] = []; private waiters: ((r: IteratorResult<T>) => void)[] = []; private closed = false;
  send(v: T): void { const w = this.waiters.shift(); if (w) w({ done: false, value: v }); else this.items.push(v); }
  close(): void { this.closed = true; for (const w of this.waiters) w({ done: true, value: undefined }); }
  async *[Symbol.asyncIterator](): AsyncGenerator<T> {
    for (;;) {
      if (this.items.length > 0) { yield this.items.shift() as T; continue; }
      if (this.closed) return;
      const r = await new Promise<IteratorResult<T>>((res) => { this.waiters.push(res); });
      if (r.done) return;
      yield r.value;
    }
  }
}
//--
class Base<T> {
  calls = 0;
  constructor(protected v: T) {}
  async load(n: number): Promise<T> { this.calls++; await sleepMs(2); if (n > 0) return this.load(n - 1); return this.v; }
}
//--
class Derived<T> extends Base<T> {
  override async load(n: number): Promise<T> { const r = await super.load(n); this.calls += 10; return r; }
}
