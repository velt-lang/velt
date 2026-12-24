// The right side itself replaces the tuple an assignment writes an element of: the element of the
// old tuple is set, as in Node, so the new one stays as it was made.
const c = (b) => b;

function numbers() {
  let t = [1, 2];
  const o = [];
  t[0] = (t = [3, 4])[1];
  o.push(t[0], t[1]);
  t[0] = c(false) ? (t = [5, 6])[1] : 9;
  o.push(t[0], t[1]);
  t[0] += (t = [7, 8])[1];
  o.push(t[0], t[1]);
  t[1] = c(true) ? (t = [10, 11])[0] : 9;
  o.push(t[0], t[1]);
  return o.join();
}

function texts() {
  const o = [];
  let t = [1, "a"];
  for (let i = 0; i < 4; i++) {
    t[1] = c(i % 2 === 0) ? (t = [2, `z${i}`])[1] : `k${i}`;
    o.push(t[1]);
    t[1] += (t = [3, `y${i}`])[1];
    o.push(t[1]);
    t[0] = (t = [4, `x${i}`])[1].length;
    o.push(`${t[0]}`);
  }
  return o.join();
}

function arrays() {
  let t = [["a"], "b"];
  const first = t;
  t[0] = [(t = [["c"], "d"])[1]];
  return `${first[0].join()} ${first[1]} ${t[0].join()} ${t[1]}`;
}

function inside() {
  let q = { p: [1, "a"], n: 1 };
  q.p[1] = c(false) ? (q = { p: [2, "b"], n: 2 }).p[1] : "c";
  const one = q.p[1];
  q.n = (q = { p: [3, "d"], n: 3 }).p[0] + 10;
  return `${one} ${q.p[1]} ${q.n}`;
}

// The variable's old object is handed to a literal first: the assignment still writes into it.
const named = (n) => ({ list: [n], s: `s${n}` });
const size = (xs) => xs.length;

function handed() {
  let t = named(1);
  const n = size([t]);
  t.s = (t = named(2)).s;
  let p = [[1], "p"];
  const text = JSON.stringify([p, p]);
  p[1] += (p = [[2], "q"])[1];
  return `${n} ${text}`;
}

// The assignment is a value itself.
function valued() {
  let t = [1, 2];
  const y = (t[0] = (t = [3, 4], 5));
  t[1] = t[0] = (t = [6, 7], 8);
  return `${y} ${t.join()}`;
}

console.log(numbers());
console.log(texts());
console.log(arrays());
console.log(inside());
console.log(handed());
console.log(valued());
