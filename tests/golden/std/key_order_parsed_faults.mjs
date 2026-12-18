// Node twin of key_order_parsed_faults.velt.
function main() {
  const two = JSON.parse('{"b":{"label":"b","kids":[]},"a":{"label":"a","kids":[]}}');
  two.b.kids.push(two.b);
  let t = two.a;
  for (let i = 0; i < 1000000; i++) {
    const k = { label: "k", kids: [] };
    t.kids.push(k);
    t = k;
  }
  try {
    console.log(JSON.stringify(two).length);
  } catch (e) {
    console.log(e instanceof TypeError ? "TypeError" : e instanceof RangeError ? "RangeError" : "other");
  }
}
main();
