// One object under each member of a union (#5379) in a program where a `struct` implements the
// interface too, so that members are compared pair by pair: equality holds between all pairs,
// and a set keeps one. A proxy is one object under every member as well.

class Tag {
  n;
  call() {
    return "tag" + this.n;
  }
}

class Dog {
  constructor(name) {
    this.name = name;
  }
  call() {
    return this.name;
  }
}

class Puppy extends Dog {}

const p = new Puppy("rex");
const tagged = new Tag();
tagged.n = 1;
const tag = tagged;
const xs = [p, p, p, tag, new Puppy("rex")];
for (const x of xs) {
  console.log(xs.map((y) => (x === y ? 1 : 0)).join(" "), xs.indexOf(x), xs.lastIndexOf(x));
}
console.log(new Set(xs).size);
const ys = [p, p, tag];
console.log(ys[0] === ys[1], ys[1] === ys[0], ys[1] === ys[2], new Set(ys).size);
const m = new Map([[p, "p"]]);
console.log(m.get(p), m.get(tag));
const px = new Proxy(p, {});
const ps = [px, px, px];
console.log(ps[0] === ps[1], ps[1] === ps[2], ps[0] === ps[2], new Set(ps).size, ps.indexOf(p));
