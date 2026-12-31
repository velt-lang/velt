// Signals in the browser: a signal knows what read it. One page, one thread, so what is running
// now may be a module variable here.

export type Readers = Set<Reader>;
export interface Reader {
  sources: Readers[] | null;
  stale(): void;
}

let reader: Reader | null = null;
const queue = new Set<Effect>();

/** Runs `run` with its reads kept for `who` (null: nobody). */
function reading<T>(who: Reader | null, run: () => T): T {
  const outer = reader;
  reader = who;
  try {
    return run();
  } finally {
    reader = outer;
  }
}

declare const __DEV__: boolean;

/** Reads while a page is built: a component's body runs once, so nothing would ever follow them. */
const building: Reader = { sources: null, stale() {} };

export const unread = <T>(run: () => T): T => reading(null, run);
export const build = <T>(run: () => T): T => reading(building, run);

/** Who reads now; null: nobody who should be told. */
export const readerNow = (): Reader | null => (reader === building ? null : reader);
export const inBuild = (): boolean => reader === building;

/** Notes who reads in `readers` (made at the first), and gives them back. */
export function track(readers: Readers | null): Readers | null {
  if (reader === null) return readers;
  if (reader === building) {
    if (__DEV__) console.error(new Error("A signal's .value was read while the page is built, and the page will not follow it. In JSX write {count}, or {computed(() => …)}; for the value of this moment write count.peek()."));
    return readers;
  }
  readers ??= new Set();
  if (!readers.has(reader)) {
    readers.add(reader);
    (reader.sources ??= []).push(readers);
  }
  return readers;
}

function forget(who: Reader): void {
  if (who.sources === null) return;
  for (const readers of who.sources) readers.delete(who);
  who.sources = null;
}

export function tell(readers: Readers | null): void {
  if (readers !== null && readers.size > 0) for (const r of [...readers]) r.stale();
}

export class Signal<T> {
  private readers: Readers | null = null;
  constructor(private now: T) {}

  get value(): T {
    this.readers = track(this.readers);
    return this.now;
  }

  /** The value of this moment, for a component's body. */
  peek(): T {
    return this.now;
  }

  set value(next: T) {
    if (__DEV__ && reader instanceof Effect && reader.renders) console.error(new Error("A signal is written while a component renders. Write it in a handler, or make the value with computed()."));
    if (Object.is(next, this.now)) return;
    this.now = next;
    tell(this.readers);
  }
}

export class Computed<T> implements Reader {
  sources: Readers[] | null = null;
  private readers: Readers | null = null;
  private fresh = false;
  private now!: T;
  constructor(private make: () => T) {}

  stale(): void {
    if (!this.fresh) return;
    this.fresh = false;
    tell(this.readers);
  }

  /** The value of this moment, for a component's body. */
  peek(): T {
    return reading(null, () => this.value);
  }

  get value(): T {
    this.readers = track(this.readers);
    if (!this.fresh) {
      forget(this);
      this.fresh = true;
      this.now = reading(this, this.make);
    }
    return this.now;
  }
}

export class Effect implements Reader {
  sources: Readers[] | null = null;
  private ended = false;
  /** `depth`: of its owner, parents run first; `renders`: a component's render function. */
  constructor(private run: () => void, readonly depth = 0, readonly renders = false, made?: (e: Effect) => void) {
    made?.(this);
    this.go();
  }

  go(): void {
    queue.delete(this);
    if (this.ended) return;
    forget(this);
    reading(this, this.run);
  }

  stale(): void {
    if (queue.size === 0) queueMicrotask(flush);
    queue.add(this);
  }

  end(): void {
    this.ended = true;
    queue.delete(this);
    forget(this);
  }
}

function flush(): void {
  // What an effect makes stale runs in the same flush.
  while (queue.size > 0) {
    const now = [...queue];
    if (now.length > 1) now.sort((a, b) => a.depth - b.depth);
    for (const e of now) if (queue.has(e)) e.go();
  }
}

export const signal = <T>(value: T): Signal<T> => new Signal(value);
export const computed = <T>(make: () => T): Computed<T> => new Computed(make);
