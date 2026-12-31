// Signals in the browser: a signal knows what read it. One page, one thread, so what is running
// now may be a module variable here.

export interface Reader {
  sources: Set<Set<Reader>>;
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
const building: Reader = { sources: new Set(), stale() {} };

export const unread = <T>(run: () => T): T => reading(null, run);
export const build = <T>(run: () => T): T => reading(building, run);

function track(readers: Set<Reader>): void {
  if (reader === building) {
    if (__DEV__) console.error(new Error("A signal's .value was read while the page is built, and the page will not follow it. In JSX write {count}, or {computed(() => …)}; for the value of this moment write count.peek()."));
  } else if (reader !== null) {
    readers.add(reader);
    reader.sources.add(readers);
  }
}

function forget(who: Reader): void {
  for (const readers of who.sources) readers.delete(who);
  who.sources.clear();
}

export class Signal<T> {
  private readers = new Set<Reader>();
  constructor(private now: T) {}

  get value(): T {
    track(this.readers);
    return this.now;
  }

  /** The value of this moment, for a component's body. */
  peek(): T {
    return this.now;
  }

  set value(next: T) {
    if (Object.is(next, this.now)) return;
    this.now = next;
    for (const r of [...this.readers]) r.stale();
  }
}

export class Computed<T> implements Reader {
  sources = new Set<Set<Reader>>();
  private readers = new Set<Reader>();
  private fresh = false;
  private now!: T;
  constructor(private make: () => T) {}

  stale(): void {
    if (!this.fresh) return;
    this.fresh = false;
    for (const r of [...this.readers]) r.stale();
  }

  /** The value of this moment, for a component's body. */
  peek(): T {
    return reading(null, () => this.value);
  }

  get value(): T {
    track(this.readers);
    if (!this.fresh) {
      forget(this);
      this.fresh = true;
      this.now = reading(this, this.make);
    }
    return this.now;
  }
}

export class Effect implements Reader {
  sources = new Set<Set<Reader>>();
  private ended = false;
  constructor(private run: () => void) {
    this.go();
  }

  go(): void {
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
    forget(this);
  }
}

function flush(): void {
  // Effects an effect makes stale run in the same flush.
  for (const e of queue) {
    queue.delete(e);
    e.go();
  }
}

export const signal = <T>(value: T): Signal<T> => new Signal(value);
export const computed = <T>(make: () => T): Computed<T> => new Computed(make);
