const px = new Proxy({ q: 1 }, {});
console.log(px.q);
const parsed = JSON.parse('{"y":1,"s":"a long text for the heap","t":{"u":[1]}}');
const one = parsed;
console.log(JSON.stringify({ ...one }), Object.keys(one).join());
console.log(JSON.stringify({ z: 0, ...one, y: 9 }));
export {};
