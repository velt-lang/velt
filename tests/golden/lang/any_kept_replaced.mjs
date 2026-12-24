// A number inside an array or a tuple written through `any` that its integer type can't hold stops
// the program where a read reaches it, not where a write replaces or drops it unread (#5849).
class O {
  x = [];
  t = [0, ""];
  u = [];
  n = [];
}

const o = new O();
const a = o;

// An element replaced.
a.x = [1.5, 2];
o.x[0] = 7;
console.log(o.x[0], o.x[1], o.x.length);
a.x = [1, 2.5, 3.5];
o.x[2] = 4;
o.x[1] = 3;
console.log(o.x.join(), JSON.stringify(a.x));

// One changed behind the view after a read.
a.x = [1, 2];
console.log(o.x[0]);
a.x[0] = 1.5;
o.x[0] = 9;
console.log(o.x[0], JSON.stringify(a.x));

// Growing, cutting, filling.
a.x = [1.5, 2];
o.x.push(5);
console.log(o.x[2], o.x[1], o.x.length, JSON.stringify(a.x));
a.x = [1.5, 2];
o.x.length = 0;
console.log(o.x.length, JSON.stringify(a.x));
a.x = [1.5, 2.5];
o.x.length = 1;
o.x[0] = 1;
console.log(o.x.join());
a.x = [1.5, 2.5];
o.x.fill(3);
console.log(o.x.join(), JSON.stringify(a.x));
a.x = [1, 2.5];
o.x.fill(4, 1);
console.log(o.x.join());

// A tuple's.
a.t = [2.5, "s"];
o.t[0] = 3;
console.log(o.t[0], o.t[1], JSON.stringify(a.t));
function four() {
  return 4;
}
a.t = [2.5, "s"];
o.t[0] = four();
console.log(o.t[0], o.t[1]);

// A union's, a nested array's.
a.u = [1.5, "b", 2.5];
o.u[0] = "a";
o.u[2] = 3;
o.u.push(4);
console.log(o.u.join(), JSON.stringify(a.u));
a.n = [[1.5, 2], [3]];
o.n[0][0] = 1;
console.log(o.n[0].join(), o.n[1].join());
a.n = [[1.5], [3]];
o.n[0] = [8];
o.n.push([4]);
console.log(JSON.stringify(o.n), JSON.stringify(a.n));

// By destructuring, from a loop, in a function whose `catch` takes a `TypeError`.
a.x = [1.5, 2.5];
[o.x[0], o.x[1]] = [5, 6];
console.log(o.x.join());
a.x = [0.5, 1.5, 2.5];
for (let i = 0; i < o.x.length; i++) {
  o.x[i] = i;
}
console.log(o.x.join());
function caught() {
  try {
    a.x = [1.5, 2.5, 3];
    o.x[1] = 2;
    o.x[0] = 1;
    o.x.push(4);
    console.log(o.x.join(), JSON.stringify(a.x));
    a.x = [1.5, 2.5, 3];
    console.log(o.x[2]);
    o.x.push(4);
    console.log(o.x[3]);
    o.x.length = 0;
    a.t = [2.5, "s"];
    o.t[0] = 3;
    console.log(o.x.length, o.t[0]);
  } catch (e) {
    console.log("caught", (e).message);
  }
}
caught();
