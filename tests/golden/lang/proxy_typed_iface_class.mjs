// Node twin of proxy_typed_iface_class.velt.

class Cat {
  s = 1;
  cry() {
    return "mew" + this.s;
  }
  bump() {
    this.s = this.s + 1;
    return this.s;
  }
}

class Dog {
  n = 10;
  cry() {
    return "woof" + this.n;
  }
  bump() {
    this.n += 5;
    return this.n;
  }
}

const log = [];
const cat = new Cat();
const p = new Proxy(cat, {
  set(t, k, v, r) {
    log.push("set " + String(k));
    return Reflect.set(t, k, v, r);
  },
});
const loud = p;
console.log(loud.cry(), loud.bump(), loud.cry(), cat.s, log.join(","));
const plain = new Proxy(new Cat(), {});
console.log(plain.cry());
const dog = new Proxy(new Dog(), {});
console.log(dog.cry(), dog.bump(), dog.cry());
const all = [loud, dog, new Cat()];
console.log(all.map((x) => x.cry()).join(" "));
const again = p;
console.log(again === loud, all[0] === loud, all.indexOf(dog));

const c2 = new Proxy(new Cat(), {});
const d2 = new Proxy(new Dog(), {});
const l1 = c2;
console.log(l1 === c2, new Set([l1]).has(c2));
const ls = [c2, d2, new Cat()];
const lv = ls;
console.log(lv[0] === c2, lv[1] === d2, lv.indexOf(c2), lv.indexOf(d2));

const nested = new Proxy(new Proxy(new Cat(), {}), {});
console.log(nested.cry());
