import { build, computed, type Computed, type Signal } from "./signal";
import { arrived, Cx, effect, owner, page, type Loaded } from "./owner";
import { Region, Tag, type Child, type Element } from "./jsx-runtime";
import { Cursor, place, placeOwned, removePlaced, type Placed } from "./place";

type Live<T> = Signal<T> | Computed<T>;

/** One element per item; an item's element stays as long as `by` gives the same key. */
export function For<T>(props: { each: Live<T[]> | T[]; by: (item: T) => number | string; children: (item: T) => Element }): Element {
  return new Region((at) => {
    const { each, by, children } = props;
    const start = at.put(new Text(""));
    let rows = new Map<number | string, Placed>();
    let end: Text | null = null;
    effect(() => {
      const items = Array.isArray(each) ? each : each.value;
      build(() => {
        const next = new Map<number | string, Placed>();
        const c = end === null ? at : new Cursor(start.parentNode!, start, false);
        const keys = new Set(items.map(by));
        for (const [key, row] of rows) if (!keys.has(key)) removePlaced(row);
        for (const item of items) {
          const key = by(item);
          const row = rows.get(key);
          if (row === undefined) {
            next.set(key, placeOwned(() => children(item), c));
          } else {
            if (c.next !== row.first) moveRange(row, c);
            c.prev = row.last;
            next.set(key, row);
          }
        }
        rows = next;
      });
      end ??= at.put(new Text(""));
    });
  });
}

function moveRange(row: Placed, to: Cursor): void {
  const range = document.createRange();
  range.setStartBefore(row.first);
  range.setEndAfter(row.last);
  const nodes = range.extractContents();
  to.parent.insertBefore(nodes, to.next);
}

/** One content at a time: `pick` says which, and a new one replaces the old. */
function swap(at: Cursor, pick: () => (() => Child) | null): void {
  const start = at.put(new Text(""));
  let placed: Placed | null = null;
  let shown: (() => Child) | null = null;
  effect(() => {
    const make = pick();
    if (make === shown && placed !== null) return;
    shown = make;
    build(() => {
      if (placed !== null) removePlaced(placed);
      placed = placeOwned(make ?? (() => null), placed === null ? at : new Cursor(start.parentNode!, start, false));
    });
  });
}

/** `children()` while `when` holds, else `else()`. */
export function Show(props: { when: Live<boolean>; children: () => Element; else?: () => Element }): Element {
  return new Region((at) => swap(at, () => (props.when.value ? props.children : (props.else ?? null))));
}

/** `children(value)`, made anew when the value changes. */
export function Match<T>(props: { on: Live<T>; children: (value: T) => Element }): Element {
  const content = computed(() => {
    const value = props.on.value;
    return () => props.children(value);
  });
  return new Region((at) => swap(at, () => content.value));
}

/** What a page says of a load that failed; the server's half has the same. */
const FAILED = "This part could not be loaded.";

/** The content for loaded data, `pending` until it is there. */
export function Await<T>(props: { of: Loaded<T>; pending?: Child; error?: (message: string) => Element; children: (value: T) => Element }): Element {
  const { of, pending, children } = props;
  const error = props.error ?? ((message) => new Tag("p", { class: "error", children: message }));
  const content = computed(() => {
    if (of.failed) return () => error(FAILED);
    const value = of.value;
    return value === undefined ? null : () => children(value);
  });
  const wait = () => pending;
  return new Region((at) => {
    const mark = at.hydrate && at.next instanceof Comment ? at.next : null;
    if (mark === null) {
      swap(at, () => content.value ?? wait);
      return;
    }
    // The server sent `pending` between two comments, or already put the late content there.
    at.prev = mark;
    if (content.peek() !== null) {
      swap(at, () => content.value ?? wait);
      at.prev = at.next;
      return;
    }
    const first = placeOwned(wait, at);
    const end = at.next!;
    at.prev = end;
    late.set(mark.data, () => {
      first.own.end();
      swap(new Cursor(mark.parentNode!, mark, true), () => content.value ?? wait);
    });
  });
}

/** What to do when the late content with this number is in the page. */
const late = new Map<string, () => void>();

/** Takes over from the server's script: late content is alive as soon as it comes. */
export function takeLate(): void {
  const put = page.late;
  if (put === undefined) return;
  page.late = (id) => {
    put(id);
    arrived();
    late.get(String(id))?.();
    late.delete(String(id));
  };
}

/** Makes the server's page alive. */
export function hydrate(app: () => Element, root: HTMLElement, setup?: (cx: Cx) => void): void {
  setup?.(new Cx(owner));
  build(() => place(app(), new Cursor(root, null, true)));
  takeLate();
}
