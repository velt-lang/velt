// One object that several top-level names stand for is one object on a worker too (#7147), as in Node: the handler
// itself names them, so that they reach the worker with it or with the module.
// Node has one object for the whole process: what a worker prints here is what the handler prints there.
const installOnWorkers = () => ({ spawnOn: async (_n, f) => f() });

class N {
  next = null;
  constructor(s) {
    this.s = s;
  }
}

const a1 = new N("a");
const a2 = a1;
const b1 = new N("b");
const b2 = b1;
const b3 = b2;
const c1 = new N("c");
const c2 = c1;
const c3 = c2;
const list = ["l"];
const same = list;
const inside = { list, n: 1 };
const deep = { of: { list } };
const typed = a1;
const m = new Map([["a", a1]]);
const one = new N("one");
const other = { one };

console.log("main", a1 === a2, b1 === b2 && b2 === b3, c1 === c3, list === same, inside.list === list, deep.of.list === same,
  typed === a2, m.get("a") === a2, other.one === one, a1 !== b1);
const w = installOnWorkers({ n: 1 });
console.log("two names", await w.spawnOn(0, async (_x) => a1 === a2));
console.log("three", await w.spawnOn(0, async (_x) => b1 === b2 && b2 === b3));
console.log("through a name that no function has", await w.spawnOn(0, async (_x) => c1 === c3));
console.log("an array", await w.spawnOn(0, async (_x) => list === same));
console.log("in an object", await w.spawnOn(0, async (_x) => inside.list === list && deep.of.list === same));
console.log("with a type", await w.spawnOn(0, async (_x) => typed === a2 && m.get("a") === typed));
console.log("held alone", await w.spawnOn(0, async (_x) => other.one === one));
console.log("two objects", await w.spawnOn(0, async (_x) => a1 !== b1));
