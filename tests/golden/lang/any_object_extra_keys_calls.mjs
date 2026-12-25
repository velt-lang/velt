// An `any` converted inside a call or a write through `any` keeps the keys its type lacks, as one
// converted by the program's own code does (#5360): an argument of a function, a method or a
// callback, the value of a setter or a typed field, at any depth.

const make = () => {
  const s = Object.create(null);
  s.d = 1;
  s.head = 2;
  return s;
};
const show = (s) => {
  const a = s;
  return `${a.head} ${Object.keys(a).join()} ${s.d}`;
};
const run = (f, x) => f(x);

function declared(s) {
  return show(s);
}

console.log(run(show, make()), "|", run(declared, make()));
console.log(run((c) => show(c.slots), { slots: make() }));
console.log(run((s) => show(s[0]), [make()]), "|", run((s) => show(s), make()));
console.log(run((...s) => show(s[0]), make()), "|", run(() => show, 0)(make()));

const list = [make(), make()];
console.log(list.map((s) => show(s)));
const table = { show };
console.log(table.show(make()), "|", table["show"](make()));

class Base {
  read(s) {
    return show(s);
  }
}

class Panel extends Base {
  seen = "";
  slots = {};
  set content(s) {
    this.seen = show(s);
  }
}

const typed = new Panel();
const panel = typed;
console.log(panel.read(make()));
panel.content = make();
panel.slots = make();
console.log(typed.seen, "|", show(typed.slots));
const literal = { read: (s) => show(s), deep: { read: (s) => show(s) } };
console.log(literal.read(make()), "|", literal.deep.read(make()));

function component(setup) {
  return { setup };
}

const counted = component((c) => c.props.n + " " + show(c.slots));
console.log(counted.setup({ props: { n: 3 }, slots: make() }));
