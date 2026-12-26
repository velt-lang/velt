const currentWorker = () => 0;
const workerCount = () => 1;
/** Velt's `spawn`, on the one thread here. */
const spawn = async (w) => (typeof w === "function" ? w() : w);
/** What the program uses of Velt's `channel`. */
function channel() {
  const items = [];
  const waiting = [];
  return {
    async send(v) {
      if (waiting.length > 0) waiting.shift()(v);
      else items.push(v);
    },
    receive() {
      return items.length > 0
        ? Promise.resolve(items.shift())
        : new Promise((done) => waiting.push(done));
    },
  };
}
const ROUNDS = 1000;
const TASKS = 4;
function away() {
    return (currentWorker() + 1) % workerCount();
}
class Box {
    text;
    constructor(text){
        this.text = text;
    }
}
async function now(n) {
    return new Box("v" + n);
}
async function later(n) {
    await Promise.resolve();
    return new Box("v" + n);
}
async function fails(n, wait) {
    if (wait) {
        await Promise.resolve();
    }
    throw new Error("e" + n);
}
async function deep(n, d) {
    if (d === 0) {
        return n % 2 === 0 ? await now(n) : await later(n);
    }
    const b = await deep(n, d - 1);
    return new Box(b.text);
}
async function alone(n) {
    let sum = (await now(n)).text.length + (await later(n)).text.length;
    sum += (await deep(n, 5)).text.length;
    try {
        await fails(n, n % 2 === 0);
    } catch (e) {
        sum += e.message.length;
    }
    return sum;
}
async function stored(n) {
    const a = now(n);
    const b = later(n);
    const c = fails(n, true);
    let sum = (await b).text.length + (await a).text.length;
    try {
        await c;
    } catch (e) {
        sum += e.message.length;
    }
    return sum;
}
async function twice(n) {
    const a = later(n);
    const b = now(n);
    const one = await a;
    const two = await a;
    return one.text.length + two.text.length + (await b).text.length + (await b).text.length;
}
async function captured(n) {
    const p = later(n);
    const read = async ()=>(await p).text.length;
    const both = await Promise.all([
        read(),
        read()
    ]);
    return both[0] + both[1] + (await p).text.length;
}
async function joined(n) {
    const all = await Promise.all([
        now(n),
        later(n),
        deep(n, 3)
    ]);
    let sum = 0;
    for (const b of all){
        sum += b.text.length;
    }
    const won = await Promise.race([
        later(n),
        deep(n, 4)
    ]);
    sum += won.text.length;
    for (const r of (await Promise.allSettled([
        later(n),
        fails(n, true),
        fails(n, false)
    ]))){
        sum += r.status === "fulfilled" ? 1 : 10;
    }
    return sum;
}
async function handed(n) {
    const p = later(n);
    const q = spawn((async ()=>(await p).text.length)(), {
        worker: away()
    });
    const r = spawn(later(n), {
        worker: away()
    });
    return (await r).text.length + await q;
}
async function woken(n) {
    const ch = channel(1);
    const got = (async ()=>(await ch.receive() ?? new Box("")).text.length)();
    const send = async ()=>{
        await ch.send(new Box("v" + n));
    };
    const sent = spawn(send(), {
        worker: away()
    });
    const len = await got;
    await sent;
    return len;
}
async function dropped(n) {
    const ran = [];
    const mark = async ()=>{
        await Promise.resolve();
        ran.push((await now(n)).text.length);
    };
    void mark();
    void mark();
    const never = new Promise((resolve)=>{});
    const won = await Promise.race([
        never,
        later(n)
    ]);
    while(ran.length < 2){
        await Promise.resolve();
    }
    return won.text.length + ran[0] + ran[1];
}
async function work(t) {
    const sums = [
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0
    ];
    for(let i = 0; i < ROUNDS; i++){
        const n = t * ROUNDS + i;
        sums[0] += await alone(n);
        sums[1] += await stored(n);
        sums[2] += await twice(n);
        sums[3] += await captured(n);
        sums[4] += await joined(n);
        sums[5] += await handed(n);
        sums[6] += await woken(n);
        if (i % 10 === 0) {
            sums[7] += await dropped(n);
        }
    }
    return sums;
}
async function main() {
    const tasks = [];
    for(let t = 0; t < TASKS; t++){
        tasks.push(spawn(work(t), {
            worker: t % workerCount()
        }));
    }
    for (const s of (await Promise.all(tasks))){
        console.log(s.join(" "));
    }
}
main();
