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
