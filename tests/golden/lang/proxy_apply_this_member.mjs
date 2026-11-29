// Node twin of proxy_apply_this_member.velt: the same program with its types removed.
const add = (a, b) => a + b;
const traced = new Proxy(add, {
  apply(t, thisArg, args) {
    const who = thisArg === undefined ? "undefined" : Array.isArray(thisArg) ? "array" : thisArg.name;
    return `${who}:${t(args[0], args[1])}`;
  },
});

// A typed receiver that may be `undefined`: the receiver when it is defined, else `undefined`.
function viaArr(a) {
  return a?.[0]?.(1, 2);
}

function viaRec(r) {
  return r?.t?.(3, 4);
}

function main() {
  console.log(viaArr([traced]), viaArr(undefined), viaRec({ name: "r", t: traced }), viaRec(undefined));
  const o = { name: "o", t: traced };
  const k = "t";
  console.log(o.t(1, 2), o[k](1, 2), o["t"](1, 2));
  console.log(o.t?.(3, 4), o?.t(3, 4), o?.[k](3, 4), o?.[k]?.(3, 4));
  // Parentheses keep the reference.
  console.log((o.t)(1, 2), (o["t"])(3, 4), (o[k])(5, 6));
  const arr = [traced];
  console.log(arr[0](5, 6), arr[0]?.(5, 6));
  // An optional read of a typed object (`any[]`, a record) that can't be `null`.
  const rec = { name: "rec", t: traced };
  console.log(arr?.[0]?.(1, 1), arr?.[0](2, 2), rec?.t?.(3, 3), rec?.[k]?.(4, 4), rec?.t(5, 5));
  const maybe = [traced];
  const gone = undefined;
  console.log(maybe?.[0]?.(6, 6), gone?.[0]?.(7, 7));
  const none = null;
  console.log(none?.[k](1, 2), o.missing?.(1, 2));
  const plain = traced;
  console.log(plain(7, 8));
  try {
    o.nothing(1);
  } catch (e) {
    console.log(e.message);
  }
}

main();
