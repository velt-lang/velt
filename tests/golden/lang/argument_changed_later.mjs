// An argument that is an array or a class instance, or the one a method is called on, beside a later
// argument that changes it: `xs.push(takeLast(xs))`. The callee gets the one object, changed (#5957).
// Node twin: argument_changed_later.mjs.
// check: no leaks
function takeLast(xs) {
  return xs.pop() ?? 0;
}

function grow(xs) {
  for (let i = 0; i < 100; i++) {
    xs.push(i);
  }
  return xs.length;
}

function first(xs, extra) {
  return xs[0] + extra.length + xs.length;
}

function clear(xs) {
  xs.length = 0;
  return 5;
}

const xs = [1, 2, 3];
xs.push(takeLast(xs));
console.log(xs.join());
console.log(first(xs, [takeLast(xs)]), xs.join());
xs.push(grow(xs));
console.log(xs.length, xs[xs.length - 1]);
console.log(first(xs, [grow(xs)]), xs.length);
xs.unshift(takeLast(xs), takeLast(xs));
console.log(xs.length, xs[0], xs[1]);
xs.splice(1, takeLast(xs) > 0 ? 2 : 1, takeLast(xs));
console.log(xs.length, xs[1]);
console.log(xs.indexOf(takeLast(xs)), xs.slice(0, clear(xs)).join(), xs.length);
const ys = [[1], [2]];
ys.push(ys.pop(), ys.pop());
console.log(JSON.stringify(ys));
ys[0] .push(takeLast(ys[0]));
console.log(JSON.stringify(ys));

class Q {
  items = [3, 1, 2];
  next() {
    return this.items.shift() ?? -1;
  }
  turn() {
    this.items.push(this.next());
    this.items.push(this.items.length, this.next());
  }
}

const q = new Q();
q.turn();
q.turn();
console.log(q.items.join());

class C {
  n = 1;
  up() {
    return ++this.n;
  }
  add(k) {
    this.n += k;
    return this;
  }
}

const c = new C();
console.log(c.add(c.up()).add(c.up()).n);

function g(a, b, n) {
  a.n += n;
  return a.n + "," + b.n;
}

console.log(g(c, c, c.up()), c.n);
