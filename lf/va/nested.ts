type In = { v: number; w?: number }
type Out = { i: In; l: In[] }
const o: any = { i: { v: 1 }, l: [{ v: 2 }, { v: 3, w: 4 }], more: true };
const t = o as Out; t.i.v = 10; t.l[1].w = 40; t.l.push({ v: 5 }); t.i.w = 1;
console.log(JSON.stringify(o)); const i: any = o.i; (i as In).v++; console.log(t.i.v, t.l.length)
