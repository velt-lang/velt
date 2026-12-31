// For both checkers: tsc with web/browser, and Velt (once its compiler calls a tag with an `Out`).
import { component, defineInjectable, Define, type Child, type Signal } from "velvet/core";

interface Book {
  id: number;
  title: string;
}
class Likes {
  readonly count: Signal<number>;
  constructor(count: Signal<number>) {
    this.count = count;
  }
}
export const likes = defineInjectable("likes", ({ signal }) => new Likes(signal(0)));

export const List = component<{ books: Book[] } & Define.Slot<"row", Book> & Define.Slot<"default">>(({ props, slots, signal, inject }) => {
  const all = inject(likes);
  const form = signal({ filter: "", seen: [0] });
  const open = signal(true);
  // An object of a class goes in as a field.
  const kept = signal({ likes: all });
  const mixed: Child = ["a", open.value && "b", ["c", 1], null];
  return () => (
    <>
      {props.books.length + all.count.value + form.seen.length} {form.filter}
      {open.value && props.books.map((b) => <Row key={b.id} book={b} show={(x) => slots.row?.(x) ?? x.title} />)}
      {props.books.map((b) => b.id > 0 && <Row key={b.id} book={b} show={(x) => x.title} />)}
      {["a", "b"]}
      {mixed} {kept.likes.count.value}
      {slots.default?.() ?? "nothing below"}
    </>
  );
});

const Row = component<{ book: Book; show: (b: Book) => Child }>(({ props }) => () => <>{props.show(props.book)}</>);
