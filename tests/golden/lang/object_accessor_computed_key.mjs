// Node twin of object_accessor_computed_key.velt.
const NAME = "title";
const TAG = /* @__PURE__ */ Symbol("tag");
var Key = /* @__PURE__ */ ((Key2) => {
  Key2["Size"] = "size";
  return Key2;
})(Key || {});
function main() {
  const st = { v: "a", n: 1 };
  const o = {
    get [NAME]() {
      return st.v;
    },
    set [NAME](x) {
      st.v = x + "!";
    },
    get ["plain"]() {
      return st.n;
    }
  };
  console.log(o.title, o[NAME], o.plain);
  o.title = "b";
  o[NAME] += "c";
  console.log(st.v, o.title);
  console.log(Object.keys(o).join(), "title" in o);
  const s = {
    get [TAG]() {
      return st.n * 2;
    },
    set [TAG](x) {
      st.n = x;
    }
  };
  s[TAG] = 5;
  console.log(st.n, s[TAG]);
  const named = {
    get [NAME]() {
      return "n:" + st.v;
    },
    set [NAME](x) {
      st.v = x;
    },
    show() {
      return `<${st.v}>`;
    }
  };
  named.title = "z";
  console.log(named.title, named.show());
  const a = {
    id: 1,
    get ["size" /* Size */]() {
      return st.n;
    }
  };
  st.n = 9;
  console.log(a.size, a.id, JSON.stringify(a));
}
main();
