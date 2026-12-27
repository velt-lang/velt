// Node twin of constant_names_class_untyped.velt: prints its .out.

function kind(v) {
  try {
    return v.constructor;
  } catch (e) {
    return null;
  }
}
const LIST = [kind(1), kind("a"), kind(new Date(0))];

class Folder {
  n;
  constructor() {
    this.n = LIST.length;
  }
  static make() {
    return new Folder();
  }
  static size(k) {
    return LIST.length + k;
  }
  static count = 7;
}
class Other extends Folder {
  static own() {
    return SECOND.length;
  }
}
class Third {
  static third() {
    return new Other();
  }
  static get two() {
    return SECOND[1];
  }
}

const SECOND = [kind({}), kind([])];
console.log(LIST.length, new Folder().n, kind(new Folder()) === Folder, kind(new Other()) === Other);

const k = kind(new Folder());
console.log(k.make().n, k.size(4), k.count, Object.keys(k).join());
k.count = 8;
const o = kind(new Other());
console.log(Folder.count, o.own(), o.make().n, o.size(1), o.count);
const t = kind(new Third());
console.log(t.third().n, t.two === SECOND[1], "make" in k, "none" in k, t.name);

class First {
  static make() {
    return NAMES.length;
  }
}
class Later {
  static size() {
    return NAMES.length + MORE.length;
  }
}
function names(...ks) {
  try {
    return ks.map((c) => c.name);
  } catch (e) {
    return [];
  }
}
const NAMES = names(First, Later);
const MORE = names(Later, First, First);
const f = First;
const l = Later;
console.log(NAMES.join(), MORE.join(), f.make(), l.size());
