// A store at the length of an array grows it by one, also where its type has views in the program
// (an `any` converted to it): the plain array itself, and through a view the original (#5849).
class K {
  n;
  constructor(n) {
    this.n = n;
  }
}
class O {
  x = [];
  s = [];
  k = [];
  u = [];
  g = [];
}

const o = new O();
const a = o;

// Plain arrays.
const xs = [1];
xs[1] = 2;
xs[xs.length] = 3;
o.x[0] = 4;
o.x[o.x.length] = 5;
o.s[0] = "a";
o.s[0] = "b";
o.s[1] = "c";
o.k[0] = new K(1);
o.u[0] = "u";
o.u[1] = 2;
o.g[0] = [1];
o.g[0][1] = 2;
console.log(xs.join(), o.x.join(), o.s.join(), o.k.length, o.k[0].n, o.u.join(), JSON.stringify(o.g));

// Through a view: the original grows.
const nums = [1, 2];
a.x = nums;
o.x[2] = 3;
o.x[o.x.length] = 4;
console.log(o.x.length, o.x[3], JSON.stringify(nums), o.x.join());
a.x = [1.5];
o.x[1] = 3;
o.x[2] = 6;
console.log(o.x.length, o.x[1], o.x[2], JSON.stringify(a.x));
const texts = [];
a.s = texts;
for (let i = 0; i < 5; i++) {
  o.s[i] = "t" + i;
}
o.s[1] = "new";
console.log(JSON.stringify(texts), o.s.join());
const mixed = ["a", 1];
a.u = mixed;
o.u[2] = "z";
o.u[3] = 4;
console.log(JSON.stringify(mixed), o.u[1], o.u[3]);
const rows = [[1, 2]];
a.g = rows;
o.g[1] = [3];
o.g[1][1] = 4;
console.log(JSON.stringify(rows), o.g.length);

// A store over an element of another type: it is replaced unread.
const ks = [5, 6, 7];
a.k = ks;
o.k[0] = new K(10);
o.k[2] = new K(12);
o.k[3] = new K(13);
console.log(o.k[0].n, o.k[2].n, o.k[3].n, ks[1], ks.length);
const ks2 = [5, 6, 7];
a.k = ks2;
o.k[2] = new K(22);
console.log(o.k[2].n, ks2[0], ks2[1], ks2.length);
ks2.length = 1;
o.k[1] = new K(21);
console.log(o.k.length, ks2[0], ks2[1].n);

// In a loop, over either.
function fill(v, n) {
  let sum = 0;
  for (let i = 0; i < n; i++) {
    v[i] = i * 2;
    sum += v[i];
  }
  return sum;
}
const from = [9, 9];
a.x = from;
console.log(fill(o.x, 6), JSON.stringify(from));
const plain = [7];
console.log(fill(plain, 5), plain.join());

// Where a `catch` takes the error of a read.
function put(v, i, k) {
  try {
    v[i] = k;
    return "put " + v[i].n;
  } catch (e) {
    return "caught";
  }
}
const ks3 = ["s"];
a.k = ks3;
console.log(put(o.k, 1, new K(31)), put(o.k, 0, new K(30)), ks3.length);
