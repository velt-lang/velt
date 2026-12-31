/** @jsxImportSource core */
import { component, type Element } from "core";

interface Item {
  id: number;
  name: string;
}

/** One row, with a count of its own; how it looks, `show` says. */
const Row = component<{
  item: Item;
  drop: (id: number) => void;
  show: (name: string, count: number, more: () => void, drop: () => void) => Element;
}>((props, cx) => {
  const count = cx.signal(1);
  const more = () => {
    count.value += 1;
  };
  const drop = () => props.drop(props.item.id);
  return () => props.show(props.item.name, count.value, more, drop);
});

/** Things to buy: a list with keys, whose look is given by who uses it. */
export const Basket = component<{
  names: string[];
  head: (rows: number, add: () => void, turn: () => void) => Element;
  row: (name: string, count: number, more: () => void, drop: () => void) => Element;
  children?: Element;
}>((props, cx) => {
  const items = cx.signal<Item[]>(props.names.map((name, i) => ({ id: i, name })));
  const next = cx.signal(props.names.length);
  const add = () => {
    items.value = [...items.value, { id: next.value, name: `thing ${next.value}` }];
    next.value += 1;
  };
  const turn = () => {
    items.value = items.value.toReversed();
  };
  const drop = (id: number) => {
    items.value = items.value.filter((x) => x.id !== id);
  };
  return () => (
    <>
      {props.head(items.value.length, add, turn)}
      {items.value.map((x) => (
        <Row key={x.id} item={x} drop={drop} show={props.row} />
      ))}
      {props.children ?? "Nothing below"}
    </>
  );
});
