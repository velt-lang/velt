// Each interface's default accessors as a class between a class and its base class.
const Label = (B) => class extends B { get label() { return "default"; } };
const Pair = (B) => class extends B {
  get value() { return -1; }
  set value(v) { console.log("default setter", v); }
};
const Item = (B) => class extends B { get twice() { return `${this.item} ${this.item}`; } };
class Own extends Label(Object) { label = "own"; }
class Base { label = "base"; }
class FromBase extends Label(Base) {}
class Narrow extends Label(Object) { label = "a"; }
class Fixed extends Label(Object) { label = "fixed"; }
class Param extends Label(Object) { label; constructor(label) { super(); this.label = label; } }
class Taken extends Label(Object) {}
class Below extends Taken { label = "below"; }
class Lower extends Below {}
class Again extends Label(Taken) { label = "again"; }
class Over extends Taken { get label() { return "override"; } }
class Held extends Pair(Object) { value = 1; }
class Default extends Pair(Object) {}
class HeldBelow extends Default { value = 2; }
class Cell { constructor(item) { this.item = item; } }
class Shown extends Item(Cell) { twice = "field"; }
const show = (o) => console.log(o.label, o.label, o.label, o.label);
const own = new Own();
show(own);
own.label = "changed";
show(own);
const from = new FromBase();
show(from);
console.log(from.label);
show(new Narrow());
show(new Fixed());
show(new Param("param"));
const below = new Below();
show(below);
console.log(below.label);
const lower = new Lower();
lower.label = "lower";
show(lower);
console.log(lower.label, lower.label);
const again = new Again();
show(again);
console.log(again.label);
const over = new Over();
show(over);
console.log(over.label, new Taken().label, new Taken().label);
const held = new Held();
held.value = 5;
console.log(held.value, held.value, held.value);
held.value += 1;
console.log(held.value, held.value, held.value);
const heldBelow = new HeldBelow();
heldBelow.value = 6;
console.log(heldBelow.value, heldBelow.value, heldBelow.value, heldBelow.value);
heldBelow.value = 7;
console.log(heldBelow.value, heldBelow.value, heldBelow.value, heldBelow.value);
const plain = new Default();
plain.value = 8;
console.log(plain.value);
const shown = new Shown(4);
console.log(shown.item, shown.item, shown.twice, shown.twice);
const Go = (B) => class extends B { go(n) { return `default ${n}`; } };
class Runs extends Go(Object) { go = (n) => `field ${n}`; }
class HasRun { go = (n) => `base ${n}`; }
class RunsBase extends Go(HasRun) {}
class Goes extends Go(Object) {}
class RunsBelow extends Goes { go = (n) => `below ${n}`; }
const call = (o) => console.log(o.go(1), o.go(2), o.go(3));
const runs = new Runs();
call(runs);
runs.go = (n) => `other ${n}`;
call(runs);
call(new RunsBase());
const runsBelow = new RunsBelow();
call(runsBelow);
console.log(runsBelow.go(4), new Goes().go(5));
