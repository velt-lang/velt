// The program of const_read_in_constructor.velt without its types.
class P {
  x;
  name;
  constructor(x, name){
    this.x = x;
    this.name = name;
  }
}
function make(i) {
  return new P(i, `p${i}`);
}
function churn() {
  let t = 0;
  for(let i = 0; i < 50; i++)t += make(i).x;
  return t;
}
const log = [];
const waiting = [];
class Twice {
  p = make(1);
  constructor(){
    const p = this.p;
    this.p = make(2);
    churn();
    log.push(`${p?.name} ${this.p?.name}`);
  }
}
class Starts {
  p = make(3);
  constructor(){
    waiting.push(look(this));
    this.p = make(4);
    churn();
  }
}
async function look(s) {
  const p = s.p;
  await Promise.resolve();
  churn();
  log.push(`${p?.name} ${s.p?.name}`);
}
class Calls {
  p = make(5);
  constructor(){
    const again = ()=>{
      this.set(6);
    };
    log.push(during(this, again));
    this.p = make(7);
  }
  set(i) {
    this.q = make(i);
  }
  q = null;
}
function during(c, again) {
  const p = c.p;
  const q = c.q;
  again();
  churn();
  return `${p?.name} ${q?.name} ${c.q?.name}`;
}
class Base {
  constructor(seen){
    seen(this);
  }
  first() {
    return null;
  }
}
class Derived extends Base {
  p = make(8);
  constructor(){
    super((b)=>log.push(`${b.first() === null}`));
    const p = this.p;
    this.p = make(9);
    churn();
    log.push(`${p?.name} ${p === this.p}`);
  }
}
async function main() {
  new Twice();
  new Starts();
  new Calls();
  new Derived();
  await Promise.all(waiting);
  console.log(log.join("\n"));
}
await main();
