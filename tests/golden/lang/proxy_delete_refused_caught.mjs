// Node twin of tests/golden/lang/proxy_delete_refused_caught.velt.
function tryDel(label, o, k) {
  try {
    const r = delete o[k];
    console.log(label, "deleted", r);
  } catch (e) {
    console.log(label, e instanceof TypeError, e.message);
  }
}
const no = new Proxy({}, {
  deleteProperty(t, k) {
    console.log("trap", String(k));
    return false;
  },
});
const yes = new Proxy({ q: 1 }, {
  deleteProperty(t, k) {
    console.log("trap", String(k));
    return true;
  },
});
tryDel("no", no, "q");
tryDel("yes", yes, "q");
const xs = [1, 2];
tryDel("arr", xs, "length");
const s = "abc";
tryDel("str", s, 0);
