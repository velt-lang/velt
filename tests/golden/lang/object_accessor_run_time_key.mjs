// Node twin of object_accessor_run_time_key.velt.
function target(obj, key2, write) {
  return {
    get [key2]() {
      return obj[key2];
    },
    set [key2](v) {
      write(v);
    }
  };
}
const st = { name: "a" };
const t = target(st, "name", (v) => {
  st.name = v + "!";
});
console.log(t["name"]);
t["name"] = "b";
console.log(st.name, t["name"], Object.keys(t).join());
let n = 1;
const log = [];
function key(k2) {
  log.push(k2);
  return k2;
}
const o = {
  before: key("v"),
  get [key("get")]() {
    if (n > 5) {
      throw new RangeError("too big");
    }
    return n;
  },
  set [key("get")](v) {
    if (v < 0) {
      throw new Error("negative");
    }
    n = v * 2;
  },
  get [`only${n}`]() {
    return "read";
  },
  ...{ spread: 3, before: "again" },
  [key("plain")]: 4,
  last: [1]
};
console.log(log.join(), Object.keys(o).join());
console.log(o.get, o.only1, "get" in o, "none" in o, JSON.stringify(o));
console.log(o);
o.get = 2;
o.plain++;
o.added = true;
console.log(n, o.get, { ...o });
for (const k2 in o) {
  console.log(k2, o[k2]);
}
console.log(Object.entries(o).length, Object.values(o).join("|"));
const { get, ...rest } = o;
console.log(get, Object.keys(rest).join());
try {
  o.get = -1;
} catch (e) {
  console.log(e.message);
}
try {
  o.only1 = 1;
} catch (e) {
  console.log(e instanceof TypeError);
}
n = 9;
try {
  console.log(o.get);
} catch (e) {
  console.log(e.name, e.message);
}
n = 1;
const d = Reflect.getOwnPropertyDescriptor(o, "get");
console.log(d?.enumerable, typeof d?.get, typeof d?.set, d?.value);
delete o.get;
console.log(o.get, "get" in o, Object.keys(o).join());
const k = String("x");
const over = {
  get [k]() {
    return "gone";
  },
  x: "value",
  y: "gone",
  get [k + "y"]() {
    return "xy";
  }
};
over.x = "written";
console.log(over.x, over.xy, over.y, Object.keys(over).join());
function tagged(tag2) {
  return {
    get [tag2]() {
      return "tagged";
    },
    size: 2
  };
}
const tag = /* @__PURE__ */ Symbol("tag");
const held = tagged(tag);
console.log(held[tag], held.size, tag in held, Object.keys(held).join());
const FIXED = "fixed";
var E = /* @__PURE__ */ ((E2) => {
  E2["A"] = "ea";
  return E2;
})(E || {});
const later = String("lat") + "er";
let last = null;
class Maker {
  make(k2, n2) {
    return {
      get [FIXED]() {
        return 1;
      },
      get ["ea" /* A */]() {
        return 2;
      },
      get [k2]() {
        return n2;
      },
      set [later](v) {
        last = v;
      }
    };
  }
}
const made = new Maker().make("dyn", 5);
made.later = "set";
console.log(made.fixed, made.ea, made.dyn, made.later, last, Object.keys(made).join());
const list = ["a", "b"].map(
  (k2) => ({
    get [k2]() {
      return k2 + "!";
    }
  })
);
console.log(list.map((x) => Object.keys(x)[0] + (x.a ?? x.b)).join());
const hidden = {
  get [later]() {
    return "unknown";
  }
};
console.log(hidden.later);
