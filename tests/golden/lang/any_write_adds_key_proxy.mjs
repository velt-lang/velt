const S = Symbol("s");
const target = {
  a: 1
};
const seen = new Proxy(target, {});
seen.mark = 1;
target.two = 2;
function symbol(o) {
  o[S] = 3;
}
symbol(target);
console.log(target.mark, seen.two, seen[S], S in target, target);
console.log(Object.keys(seen).join(), JSON.stringify(seen), "two" in seen);
const log = [];
const traced = new Proxy(target, {
  set (t, key, value) {
    log.push(String(key));
    return Reflect.set(t, key, value);
  }
});
traced.three = 3;
traced.a = 4;
console.log(log, target.a, target.three);
const own = {
  a: 1,
  go () {
    return this.a;
  }
};
own.mark = true;
console.log(own.mark, "mark" in own, own.go());
const frozen = Object.freeze({
  b: 1
});
try {
  frozen.mark = 1;
} catch (e) {
  console.log(e instanceof TypeError, e.message);
}
console.log(frozen, "mark" in frozen);
