const px = new Proxy({ q: 1 }, {});
console.log(px.q);
const record = { y: 1, s: 5 };
const held = record;
const seen = held;
console.log(JSON.stringify({ ...seen }));
export {};
