// Node twin of any_given_functions.velt.
// An object held as `any`, given without a cast where a type with functions, a `Date`, a `Map` or a
// class instance in its fields is expected, is that object: a write to either shows in both, and its
// methods run on it (#6877).
class Tag {
  name = "t";
}

const one = { n: 1 };
const item = one;
one.n = 6;
console.log(item.n, item.onClick === undefined, item === one);

const two = { n: 1 };
const other = two;
other.n = 5;
console.log(two.n);

function use(e) {
  e.n++;
  e.log?.("n is " + e.n);
  e.tags?.set("used", e.n);
  return e;
}

const held = {
  n: 1,
  tags: new Map(),
  log:(s) => console.log("log", s),
};
const entry = use(held);
console.log(held.n, entry === held, held.tags.get("used"));
entry.at = new Date(5);
entry.tag = new Tag();
console.log(held.at.getTime(), held.tag.name);

class Store {
  n = 1;
  onClick;
  made = new Date(3);
  bump() {
    this.n++;
  }
  get twice() {
    return this.n * 2;
  }
}

const store = new Store();
const asAny = store;
const view = asAny;
store.bump();
console.log(view.n, view.made.getTime());
view.n = 9;
view.onClick =() => console.log("clicked", store.n);
console.log(store.n, store.twice);
store.onClick();
view.made.setTime(77);
console.log(store.made.getTime());

// A handler that takes the target away, which the type says nothing of.
function handle(e) {
  e.target = null;
  return e.on(2);
}
const event = { target: { a: 1 }, on: (n) => n + 1 };
console.log(handle(event), event.target, Object.keys(event).join());
