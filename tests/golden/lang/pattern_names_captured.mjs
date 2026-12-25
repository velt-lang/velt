// A closure that outlives the call keeps the texts a pattern bound, made at run time.
const filler = [];
function fill() {
  for (let i = 0; i < 2000; i++) filler.push("filler".repeat((i % 12) + 1) + i);
}
class Item {
  text;
  list;
  constructor(s) {
    this.text = s + " text, made while the program runs";
    this.list = [s + " element, made while the program runs"];
  }
}
                                                

function parameter({ text }) {
  return () => text;
}
function renamed({ text: t, list: [first] }) {
  return () => t + ", " + first;
}
function constant(item) {
  const { text } = item;
  return () => text;
}
function mutable(item) {
  let { text } = item;
  return () => text;
}
function assigned(item) {
  let { text } = item;
  return () => {
    text += "!";
    return text;
  };
}
function element([first]) {
  return () => first;
}
function nested(item) {
  const { list: [first] } = item;
  const inner = () => () => first;
  return inner();
}
function used(item) {
  const { text } = item;
  const f = () => text;
  console.log(text.length);
  return f;
}
function written(item) {
  const { text } = item;
  const f = () => text;
  item.text = "new " + filler.length;
  return f;
}
const button = ({ title, size = 1 }) => () => title + size;
class Row {
  item = new Item("row");
  render() {
    const { item: { text } } = this;
    return () => text;
  }
}
async function later(item) {
  const { text } = item;
  const f = () => text;
  await Promise.resolve(0);
  fill();
  return f();
}

const made = [
  parameter(new Item("a")),
  renamed(new Item("b")),
  constant(new Item("c")),
  mutable(new Item("d")),
  assigned(new Item("e")),
  element(["f" + " text, made while the program runs " + filler.length]),
  nested(new Item("g")),
  used(new Item("h")),
  written(new Item("i")),
  button({ title: "title " + filler.length + ", made while the program runs, " }),
  new Row().render(),
];
fill();
for (const f of made) console.log(f(), f().length);

// The object lives on: both keep the text, whichever goes first.
const item = new Item("shared");
{
  const f = parameter(item);
  console.log(f());
}
fill();
console.log(item.text);

console.log(await later(new Item("late")));
const { text: atExit } = new Item("timer");
setTimeout(() => console.log(atExit), 1);
fill();
