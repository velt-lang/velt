import { Signal } from "../../../ui/browser/signal";
import { Cx as Base, owned, page, take, waiting } from "../../../ui/browser/owner";

/** What to do when the late content with this number is in the page; null: its place has gone from the page. */
export const late = new Map<string, (() => void) | null>();

/** A load: `value` is there when the render function runs (`cx.load`), or `undefined` until it comes (`cx.loadLate`). */
export class Loaded<T> {
  private now = new Signal<T | undefined>(undefined);
  private bad = new Signal(false);
  there = false;
  constructor(readonly key: string, private start: () => Promise<T>) {
    if (this.took()) return;
    if (page.wait !== undefined && key in page.wait) waiting.set(key, this);
    else this.reload();
  }

  get value(): T {
    return this.now.value as T;
  }
  get failed(): boolean {
    return this.bad.value;
  }

  took(): boolean {
    if (page.failed !== undefined && this.key in page.failed) {
      delete page.failed[this.key];
      delete page.wait?.[this.key];
      this.bad.value = this.there = true;
      return true;
    }
    if (!(this.key in page.data)) return false;
    this.there = true;
    this.now.value = take(this.key) as T;
    return true;
  }

  reload(): void {
    this.start().then(
      (v) => {
        this.there = true;
        this.bad.value = false;
        this.now.value = v;
      },
      (e) => {
        console.error(e);
        this.bad.value = this.there = true;
      },
    );
  }
}

export class Cx extends Base {
  private needed: Loaded<any>[] = [];
  late: Loaded<any>[] = [];

  /** The same as the `signal` of the library, for components that know no renderer. */
  signal<T>(value: T): Signal<T> {
    return new Signal(value);
  }

  // @ts-expect-error: another kind of load than model A's
  load<T>(key: string, start: () => Promise<T>): Loaded<T> {
    const loaded = new Loaded(key, start);
    this.needed.push(loaded);
    return loaded;
  }

  /** After the page has the component. */
  onMounted(run: () => void): void {
    this.mounted(run);
  }
  onUnmounted(run: () => void): void {
    this.ended(run);
  }

  loadLate<T>(key: string, start: () => Promise<T>): { readonly value: T | undefined; readonly failed: boolean; reload(): void } {
    const loaded = new Loaded(key, start);
    this.late.push(loaded);
    return loaded;
  }

  /** Reads what the component can't do without: it renders when all of it is there. */
  ready(): boolean {
    let all = true;
    for (const l of this.needed) if (l.value === undefined && !l.there) all = false;
    return all;
  }
}
