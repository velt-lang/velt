// A `new` of a class whose objects refer to each other in rings may collect the garbage ones first,
// and their disposes run any code of the program: what the function had read from a field before
// stays what it was, though a dispose gives the field another value. The dispose is the garbage
// object's own, or one of what it holds: a closure's captures, a generator that is not done, a type
// argument's value. Expected output: Node's, which runs no dispose here (new_may_collect.mjs).
class Part {
  text;
  list;
  constructor(text) {
    this.text = text + ", a text of more than twenty-three bytes";
    this.list = [this.text];
  }
}
class Holder {
  cur = new Part("first");
  name = "first name, a text of more than twenty-three bytes";
  list = ["first item, a text of more than twenty-three bytes"];
}
const holder = new Holder();
function replaceAll() {
  holder.cur = new Part("second");
  holder.name = "second name, a text of more than twenty-three bytes";
  holder.list = ["second item, a text of more than twenty-three bytes"];
}
class Disposing {
  [Symbol.dispose]() {
    replaceAll();
  }
}
class Ring {
  me = null;
  [Symbol.dispose]() {
    replaceAll();
  }
}
class Keeper {
  me = null;
  run = null;
}
class Paused {
  me = null;
  steps = null;
}
class Cell {
  me = null;
  value = null;
}
function* steps() {
  try {
    yield 1;
    yield 2;
  }
  finally {
    replaceAll();
  }
}
// Two garbage rings each: a collection is due every few thousand of them, sometimes at the `new`
// of the function that reads.
function rings() {
  for (let i = 0; i < 2; i++) {
    const r = new Ring();
    r.me = r;
  }
}
function keepers() {
  for (let i = 0; i < 2; i++) {
    const k = new Keeper();
    k.me = k;
    const d = new Disposing();
    k.run = () => d !== null;
  }
}
function paused() {
  for (let i = 0; i < 2; i++) {
    const p = new Paused();
    p.me = p;
    p.steps = steps();
    p.steps.next();
  }
}
function cells() {
  for (let i = 0; i < 2; i++) {
    const c = new Cell();
    c.me = c;
    c.value = new Disposing();
  }
}
class Plain {
  me = null;
}
function plain() {
  const p = new Plain();
  p.me = p;
  return p;
}
// Takes the room of what was given back.
function others() {
  return new Part("other").list.length;
}
// Each way to read, and what makes the `new`.
function inPlace(h) {
  const p = h.cur;
  const q = new Plain();
  q.me = q;
  const n = others();
  return p.text + n;
}
function inCallee(h) {
  const p = h.cur;
  const q = plain();
  const n = others();
  return p.list[0] + n + (q.me === q);
}
function inLoop(h) {
  const p = h.cur;
  let n = 0;
  for (let i = 0; i < 3; i++) {
    n += plain().me === null ? 1 : others();
  }
  return p.text + n;
}
function use(p, name, list) {
  const q = plain();
  const n = others();
  return p.text + "; " + name + "; " + list[0] + n + (q.me === q);
}
function passed(h) {
  return use(h.cur, h.name, h.list);
}
const names = ["rings", "keepers", "paused", "cells"];
for (const [at, garbage] of [rings, keepers, paused, cells].entries()) {
  for (const read of [inPlace, inCallee, inLoop, passed]) {
    let wrong = 0;
    let said = "";
    for (let i = 0; i < 10_000; i++) {
      garbage();
      holder.cur = new Part("first");
      holder.name = "first name, a text of more than twenty-three bytes";
      holder.list = ["first item, a text of more than twenty-three bytes"];
      const now = read(holder);
      if (i === 0)
        said = now;
      if (now !== said)
        wrong++;
    }
    console.log(names[at], wrong, said);
  }
}
