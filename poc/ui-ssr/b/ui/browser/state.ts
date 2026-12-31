// Objects whose fields are followed: `const s = state({ user: { name: "" }, rows: [] })`, read and
// changed as plain objects and arrays, in place. Who reads a field hears of that field alone.

import { tell, track, unread, type Readers } from "../../../ui/browser/signal";

const made = new WeakMap<object, object>();
/** Of a followed object, the object itself. */
const RAW = Symbol("raw");
/** Read by whoever looks at which keys there are: `for…of`, `map`, `Object.keys`. */
const KEYS = Symbol("keys");
/** These change an array: what they read on the way is not what the caller reads. */
const changing = new Set(["push", "pop", "shift", "unshift", "splice", "sort", "reverse", "fill", "copyWithin"]);

const plain = (v: unknown): v is object => {
  if (typeof v !== "object" || v === null) return false;
  const p = Object.getPrototypeOf(v);
  return p === Object.prototype || p === null || Array.isArray(v);
};

export function state<T extends object>(it: T): T {
  if (!plain(it) || (it as any)[RAW] !== undefined) return it;
  let p = made.get(it);
  if (p === undefined) made.set(it, (p = new Proxy(it, new Followed())));
  return p as T;
}

export const raw = <T>(v: T): T => (typeof v === "object" && v !== null ? ((v as any)[RAW] ?? v) : v);

class Followed implements ProxyHandler<any> {
  private readers = new Map<PropertyKey, Readers | null>();

  private read(key: PropertyKey): void {
    const had = this.readers.get(key) ?? null, now = track(had);
    if (now !== had) this.readers.set(key, now);
  }

  get(it: any, key: PropertyKey, self: any): unknown {
    if (key === RAW) return it;
    const v = Reflect.get(it, key, self);
    if (typeof v === "function") {
      if (Array.isArray(it) && changing.has(key as string)) return (...args: unknown[]) => unread(() => v.apply(self, args));
      return v;
    }
    if (typeof key === "symbol") return v;
    this.read(key);
    return plain(v) ? state(v) : v;
  }

  set(it: any, key: PropertyKey, v: unknown): boolean {
    v = raw(v);
    const had = Object.hasOwn(it, key), old = it[key], length = it.length;
    it[key] = v;
    if (!had || !Object.is(old, v)) tell(this.readers.get(key) ?? null);
    if (!had) tell(this.readers.get(KEYS) ?? null);
    // A longer or shorter array: `length` is read by all that walk it.
    if (Array.isArray(it) && key !== "length" && it.length !== length) tell(this.readers.get("length") ?? null);
    if (Array.isArray(it) && key === "length" && (v as number) < length) for (const [k, r] of this.readers) if (typeof k === "string" && Number(k) >= (v as number)) tell(r);
    return true;
  }

  deleteProperty(it: any, key: PropertyKey): boolean {
    const had = Object.hasOwn(it, key);
    delete it[key];
    if (had) {
      tell(this.readers.get(key) ?? null);
      tell(this.readers.get(KEYS) ?? null);
    }
    return true;
  }

  has(it: any, key: PropertyKey): boolean {
    if (typeof key === "string") this.read(key);
    return key in it;
  }

  ownKeys(it: any): (string | symbol)[] {
    this.read(KEYS);
    return Reflect.ownKeys(it);
  }
}
