// The function behind a converted overload set stays the one function: its state, the values it
// closes over, and the set it was converted from go on working beside it (#5461).
function pick(x, y) { return typeof x === 'number' ? 'n' + x : typeof x === 'string' ? x.length : y > 1; }
function take(r) { return r(true, 2) + ':' + r(5); }
function run() {
  console.log(take(pick), take(pick), take(pick), take(pick));
  const held = pick;
  const t = pick;
  console.log(take(t), t('abc'), t(1));
  const m = new Map ();
  m.set('a', t);
  console.log(m.get('a') (1));
  const f = () => t;
  console.log(f()(false, 0));
  let n = 0;
  const cnt = ((x, y) => { n++; return typeof x === 'number' ? 's' : true; });
  const one = cnt;
  one(1); one(2); cnt(true, 1);
  const an = cnt; an(1);
  console.log(n);
  console.log([1, 2].map(cnt).join());
}
run();
const log = [];
const e = ((t, v) => { log.push(t + v); return v; });
const e2 = e;
console.log(e2('b', 'x'), e2('a', 1));
const e3 = e; e3('zz');
const e4 = e; console.log(e4('a', 3));
const ue = e; const e5 = ue; console.log(e5('b', 'q'));
console.log(log.join());
class K { f(x) { return x('a', 9); } static s = e; }
console.log(new K().f(e), K.s('b', 'st'));
const n = ((x) => x);
const mn = n;
console.log(mn(null), mn(undefined), mn('a'), mn(3));
const u = n;
const k = u;
console.log(k(null), k(undefined), k('a'), k(3));
const tt = ((x) => Array.isArray(x) ? { a: x[0] } : [x.a, 'q']);
const t2 = tt; const r = t2({ a: 5 }); console.log(r[0], r[1], t2([1, 'z']).a);
