const S = Symbol("s");
function show(name, o) {
  const u = o;
  console.log(name, o, Object.keys(o).join(), JSON.stringify(o), "mark" in o, u.mark);
}
const plain = {
  a: 1
};
plain.mark = true;
show("plain", plain);
show("spread", {
  ...plain
});
show("another", {
  a: 2
});
delete plain.mark;
show("deleted", plain);
const counted = {
  a: 1
};
counted.n ??= 1;
counted.n += 2;
counted.n++;
counted["a key"] ||= "k";
console.log(counted, counted.n);
function symbols(o) {
  o[S] = {
    deep: 5
  };
}
const keyed = {
  a: 1
};
symbols(keyed);
console.log(keyed, S in keyed, keyed[S].deep, Object.keys(keyed), JSON.stringify(keyed));
const copied = {
  ...keyed,
  a: 7
};
console.log(copied, S in copied);
const h = {
  id: 1,
  part: {
    c: 2
  }
};
h.part.tags = [
  "x"
];
const mark = (x)=>{
  x.seen = true;
};
mark(h);
console.log(h, h.part.tags.length);
const list = [
  {
    id: 1
  },
  {
    id: 2
  }
];
for (const x of list){
  x.twice = x.id * 2;
}
console.log(list, list.map((x)=>x.twice).join());
const shapes = [
  {
    kind: "a",
    x: 1
  },
  {
    kind: "b",
    y: "q"
  }
];
for (const e of shapes){
  e.seen = true;
}
console.log(shapes, shapes.every((e)=>e.seen));
function tag(x, v) {
  const set = ()=>{
    x.__tag = v;
  };
  set();
  return x;
}
function both(u) {
  return tag(u, `t${u.id}`);
}
console.log(both({
  id: 1
}), both({
  id: 2,
  q: "q"
}));
class Box {
  v;
  constructor(v){
    this.v = v;
  }
  mark() {
    this.v.boxed = 1;
    return this.v;
  }
}
console.log(new Box({
  p: 1
}).mark());
const own = {
  a: 1,
  go () {
    return this.a;
  }
};
const arrow = {
  a: 2,
  go: ()=>7
};
own.mark = true;
arrow.mark = false;
console.log(own.mark, arrow.mark, own.go(), arrow.go(), "mark" in arrow);
const getter = {
  a: 1,
  get b () {
    return this.a + 1;
  }
};
getter.c = 3;
console.log(getter, getter.b, Object.keys(getter).join(), JSON.stringify(getter), "c" in getter);
function component(name) {
  const factory = function(props) {
    return {
      type: factory,
      props
    };
  };
  factory.__name = name;
  return factory;
}
const Defer = component("Defer");
Defer.__defer = true;
const isDefer = (f)=>f.__defer ? true : false;
console.log(Defer.__name, isDefer(Defer), isDefer(component("Other")), "__defer" in Defer);
console.log(Object.keys(Defer).join(), Defer(1).type === Defer);
