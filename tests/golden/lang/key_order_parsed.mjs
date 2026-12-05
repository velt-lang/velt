// Node twin of key_order_parsed.velt.
function main() {
  const text = '[{"a":1,"b":"x"},{"b":"y","a":2},{"c":true,"b":"z","a":3},{"a":4,"b":"w","a":5}]';
  const xs = JSON.parse(text);
  for (const x of xs) {
    console.log(x, Object.keys(x).join(","), JSON.stringify(x));
  }
  for (const k in xs[2]) {
    console.log(k);
  }
  const y = xs[1];
  y.c = true;
  console.log(y, Object.keys(y).join(","));
  const bt = '{"list":[{"b":"q","a":7}],"inner":{"c":false,"a":6,"b":"i"},"name":"n"}';
  const bx = JSON.parse(bt);
  console.log(bx, JSON.stringify(bx) == bt);
  console.log(Object.keys(bx).join(","), Object.keys(bx.inner).join(","));
  const shapes = JSON.parse('[{"r":1.5,"kind":"circle"},{"kind":"rect","h":2,"w":3}]');
  console.log(shapes, JSON.stringify(shapes));
  const lit = { b: "l", a: 9 };
  console.log(lit, JSON.stringify([lit, xs[0]]));
}
main();
