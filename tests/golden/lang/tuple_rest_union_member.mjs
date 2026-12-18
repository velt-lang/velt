// The Node twin of tests/golden/lang/tuple_rest_union_member.velt (the same program without its
// types).
function keyOf(key) {
  const k = key();
  if (!k) {
    return "off";
  }
  return k[0].__key;
}

const byId = (id) => id * 2;
byId.__key = "byId";
console.log(keyOf(() => [byId, 7]));
console.log(keyOf(() => false));
console.log(keyOf(() => null));

function head(t) {
  return t ? t[0] : "none";
}
console.log(head(["a", 7]));
console.log(head(["b"]));
console.log(head(false));
