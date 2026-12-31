// Who ends what: each component and each region of the page owns the effects made in it.

import { Effect, Signal, unread } from "./signal";

/** What the server's page brought: loaded values, and the keys still on their way. */
interface Page {
  data: Record<string, unknown>;
  wait?: Record<string, number>;
  /** Loads that failed on the server. */
  failed?: Record<string, number>;
  /** Puts late content in its place (the server's inline script). */
  late?: (id: number) => void;
}
export const page: Page = ((globalThis as any).__ui ??= { data: {} });

export class Owner {
  private ends: (() => void)[] = [];
  provided: Map<unknown, unknown> | null = null;
  constructor(readonly outer: Owner | null) {
    outer?.onEnd(() => this.end());
  }

  onEnd(run: () => void): void {
    this.ends.push(run);
  }

  end(): void {
    for (const run of this.ends.splice(0)) run();
  }
}

export let owner: Owner = new Owner(null);
const defaults = new Map<unknown, unknown>();

export function owned<T>(by: Owner, run: () => T): T {
  const outer = owner;
  owner = by;
  try {
    return run();
  } finally {
    owner = outer;
  }
}

export function effect(run: () => void): void {
  const by = owner;
  const e = new Effect(() => owned(by, run));
  by.onEnd(() => e.end());
}

/** Resolvers of the values the server still sends, by key. */
const waiting = new Map<string, Loaded<any>>();
export function arrived(): void {
  for (const [key, loaded] of waiting) {
    if (loaded.took()) waiting.delete(key);
  }
}
function take(key: string): unknown {
  const value = page.data[key];
  delete page.data[key];
  delete page.wait?.[key];
  return value;
}

export class Loaded<T> {
  private now = new Signal<T | undefined>(undefined);
  private bad = new Signal(false);
  constructor(readonly key: string, private start: () => Promise<T>) {
    if (this.took()) return;
    if (page.wait !== undefined && key in page.wait) {
      waiting.set(key, this);
    } else {
      this.reload();
    }
  }

  get value(): T | undefined {
    return this.now.value;
  }

  get failed(): boolean {
    return this.bad.value;
  }

  /** Takes what the server sent for this load, if it is there. */
  took(): boolean {
    if (page.failed !== undefined && this.key in page.failed) {
      delete page.failed[this.key];
      delete page.wait?.[this.key];
      this.bad.value = true;
      return true;
    }
    if (!(this.key in page.data)) return false;
    this.now.value = take(this.key) as T;
    return true;
  }

  reload(): void {
    this.start().then(
      (v) => {
        this.bad.value = false;
        this.now.value = v;
      },
      (e) => {
        console.error(e);
        this.bad.value = true;
      },
    );
  }
}

export class Cx {
  private own: Owner;
  constructor(own: Owner) {
    this.own = own;
  }

  set title(text: string) {
    document.title = text;
  }

  use<T>(make: () => T): T {
    for (let o: Owner | null = this.own; o !== null; o = o.outer) {
      if (o.provided?.has(make)) return o.provided.get(make) as T;
    }
    if (!defaults.has(make)) defaults.set(make, unread(make));
    return defaults.get(make) as T;
  }

  provide<T>(make: () => T, value: T): void {
    (this.own.provided ??= new Map()).set(make, value);
  }

  load<T>(key: string, start: () => Promise<T>): Loaded<T> {
    return new Loaded(key, start);
  }

  mounted(run: () => void): void {
    queueMicrotask(run);
  }

  ended(run: () => void): void {
    this.own.onEnd(run);
  }

  effect(run: () => void): void {
    owned(this.own, () => effect(run));
  }
}
