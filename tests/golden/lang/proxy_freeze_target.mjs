// check: no leaks
// `Object.freeze` of a typed `Proxy` freezes the object behind it, through proxies of proxies: a
// `delete` or a write through the proxy or of the object itself is Node's `TypeError`, and a trap
// still runs first (#6121).
                                   
const mk = () => ({ a: 1, n: 2 });
const t1 = mk();
const p1 = new Proxy(t1, {});
Object.freeze(p1);
console.log(Object.isFrozen(p1), Object.isFrozen(t1));
try {
  t1.n = 5;
  console.log("no error");
} catch (e) {
  console.log((e).message);
}
try {
  p1.n = 5;
  console.log("no error");
} catch (e) {
  console.log((e).message);
}
try {
  delete t1.a;
  console.log("no error");
} catch (e) {
  console.log((e).message);
}
try {
  delete p1.a;
  console.log("no error");
} catch (e) {
  console.log((e).message);
}
console.log(Reflect.deleteProperty(p1, "a"), Reflect.deleteProperty(t1, "a"), t1);
const t2 = { a: 1, n: 2 };
const in2 = new Proxy(t2, {});
const p2 = new Proxy(in2, {});
Object.freeze(p2);
console.log(Object.isFrozen(t2), Object.isFrozen(p2));
try {
  delete p2.a;
  console.log("no error");
} catch (e) {
  console.log((e).message);
}
try {
  delete in2.a;
  console.log("no error");
} catch (e) {
  console.log((e).message);
}
try {
  t2.n = 1;
  console.log("no error");
} catch (e) {
  console.log((e).message);
}
console.log(t2);
const log = [];
const t3 = { a: 1, n: 2 };
const p3 = new Proxy(t3, {
  deleteProperty(t, k) {
    log.push("delete " + String(k));
    return Reflect.deleteProperty(t, k);
  },
});
delete p3.a;
p3.a = 4;
const f3 = Object.freeze(p3);
try {
  delete p3.a;
  console.log("no error");
} catch (e) {
  console.log((e).name);
}
console.log(log, f3 === p3, t3);

             
             
            
 

const t4 = { a: 1, n: 2 };
const p4 = new Proxy(t4, {});
Object.freeze(p4);
try {
  delete p4.a;
  console.log("no error");
} catch (e) {
  console.log((e).message);
}
console.log(Object.isFrozen(t4), t4);

function make(k) {
  const t = { a: k, n: k };
  const p = new Proxy(t, {});
  if (k % 2) {
    Object.freeze(p);
  }
  return p;
}

let gone = 0;
for (let i = 0; i < 4; i++) {
  const o = make(i);
  try {
    delete o.a;
    gone++;
  } catch (e) {
    gone += 10;
  }
}
console.log(gone);
