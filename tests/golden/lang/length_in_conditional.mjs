"use strict";
class Path {
  round;
  #spans;
  constructor(stops, round) {
    this.round = round;
    this.#spans = this.round ? stops.length : stops.length - 1;
  }
  spans() {
    return this.#spans;
  }
}
function conditions(flag, o, xs) {
  const yes = () => flag;
  const a = flag ? xs.length : 0;
  const b = o.round ? 0 : xs.length;
  const c = xs.length > 2 ? xs.length - 1 : -1;
  const d = yes() ? xs.indexOf(2) : xs.length * 2;
  const e = o.name !== undefined ? o.name.length : xs.length;
  const f = flag && o.round ? 1 : xs.length;
  return [a, b, c, d, e, f].join();
}
function nested(flag, o, xs, k) {
  const a = flag ? (o.round ? xs.length : 0) : k;
  const b = flag ? k : o.list ? o.list.length : ((xs.length));
  const c = k + (flag ? xs.length : 0) + (o.list?.length ?? 0);
  return [a, b, c].join();
}
function operators(o, xs, k) {
  const a = o.list?.length ?? 0;
  const b = o.list?.length ?? k;
  const c = xs.length || -1;
  const d = xs.length && xs.length - 1;
  const e = ((o.list?.length ?? 0) || xs.length) + 1;
  const f = (xs.length - 1) || 1;
  const g = xs.length || 2;
  return [a, b, c, d, e, f, g].join();
}
function take(n) {
  return n;
}
function given(flag, xs) {
  return flag ? xs.length : -1;
}
async function later(flag, xs) {
  return flag ? xs.length : 0;
}
async function places(flag, xs) {
  const o = { n: flag ? xs.length : 0, u: flag ? 0 : xs.length };
  const list = [flag ? xs.length : 7];
  list.push(flag ? 8 : xs.length);
  o.n += flag ? 1 : xs.length;
  const none = flag ? null : xs.length;
  const byDefault = (n = flag ? xs.length : 5) => n;
  const all = [o.n, o.u, ...list, take(flag ? xs.length : 1), given(flag, xs)];
  return `${all.join()} ${none} ${byDefault()} ${await later(flag, xs)}`;
}
// Where nothing asks for an integer it is a `number`.
function numbers(flag, xs) {
  const a = flag ? xs.length : 0;
  const b = xs.length || 1;
  return `${a / 2} ${b / 2} ${xs[flag ? xs.length - 1 : 0]}`;
}
const three = [1, 2, 3];
console.log(new Path([1, 2], true).spans(), new Path([1, 2], false).spans());
for (const flag of [true, false]) {
  console.log(conditions(flag, { round: !flag }, three));
  console.log(conditions(flag, { round: true, name: "ab" }, [2]));
  console.log(nested(flag, { round: true, list: [4] }, three, 9), nested(flag, { round: false }, [], 9));
  console.log(operators({ round: true }, flag ? three : [], 6));
  console.log(await places(flag, three));
  console.log(numbers(flag, three));
}
console.log(operators({ round: true, list: [1, 2] }, [], 6));
