// Node twin of cast_adds_required_field.velt.
function named(p, name) {
  const n = p;
  n.name = name;
  n.tags = [
    name + "!"
  ];
  n.tags.push("t");
  return p;
}
const p = {
  x: 1
};
named(p, "first");
console.log(p, "name" in p, Object.keys(p).join(), JSON.stringify({
  ...p
}));
console.log(p.name, p.tags.length, p.tags[1]);
const plain = {
  x: 2
};
console.log(JSON.stringify(plain), "name" in plain);
function put(c, v) {
  c.before = c.value;
  c.value = v;
}
function before(c) {
  return c.before;
}
const n = {
  value: 1
};
const s = {
  value: "a"
};
put(n, 5);
put(s, "b");
console.log(before(n), n.value, before(s), s.value);
const MARK = Symbol.for("golden.mark");
function define(d) {
  d[MARK] = true;
  return d;
}
function isMarked(v) {
  return v != null && typeof v === "object" && v[MARK] === true;
}
const show = define({
  mounted (v) {
    return "at " + v;
  }
});
console.log(isMarked(show), isMarked({}), show.mounted(3));
class Square {
  side;
  label = "square";
  constructor(side){
    this.side = side;
  }
  area() {
    return this.side * this.side;
  }
}
class Dot {
  area() {
    return 0;
  }
}
function relabel(s, label) {
  s.label = label;
  return s;
}
const square = new Square(3);
relabel(square, "big");
const made = {
  label: "made",
  area () {
    return 1;
  }
};
relabel(made, "remade");
const bare = {
  area () {
    return 2;
  }
};
relabel(bare, "labelled");
console.log(square.label, made.label, bare.label, bare.area(), new Dot().area());
const DIRECTIVE = Symbol.for("demo.directive");
function defineMarked(definition) {
  definition[DIRECTIVE] = true;
  return definition;
}
const isDirective = (value)=>value != null && typeof value === "object" && value[DIRECTIVE] === true;
const hidden = defineMarked({
  props (value) {
    return value ? 1 : 2;
  }
});
console.log(isDirective(hidden), isDirective({}), hidden.props(false), Object.keys(hidden).join());
