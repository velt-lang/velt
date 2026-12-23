// check: no leaks
// An object literal made as an interface with a method may leave out an optional member of type
// `unknown`, `any` or `object`: it reads as `undefined`, and can be written later (#5766).
               
                 
               
 
                 
             
                
                
                
 
                      
            
                  
               
 
                 
              
              
 
                 
               
              
                
              
 
                           
             
                       
 

class Whole {
  plan;
  n = 2;
  id() {
    return this.n;
  }
}

function make (n) {
  return { id: () => n };
}
function nested(s) {
  return { inner: { f: () => s }, g: () => s + "!" };
}
const arrow = () => ({ id: () => 6 });
function filled(s) {
  s.plan = s.plan ?? "set";
  return `${s.id()} ${s.plan} ${s.more} ${s.count}`;
}
async function later(n) {
  await null;
  return n > 1 ? { id: () => n } : { id: () => n, plan: "p" + n };
}

const c = { id: () => 3 };
console.log(c.id(), c.plan, c.plan === undefined);
c.plan = ["w" + c.id()];
console.log(c.plan);

const l = { get: () => "g" };
console.log(l.get(), l.held, l.part, l.name, l.held?.x);
l.held = { x: "x" + l.get() };
l.part = { y: 1 };
console.log(l.held.x, l.part);

const all = [
  new Whole(),
  { id: () => 3 },
  {
    id() {
      return 4;
    },
    plan: "p",
  },
  { id: () => 5, plan: undefined },
  { id: () => 6, plan: null },
];
for (const x of all) console.log(x.id(), x.plan, x.plan === undefined);

const texts = { id: () => 1 };
const unknowns = { id: () => 2 };
const anys = make (3);
const numbers = make (4);
console.log(texts.value, unknowns.value, anys.value, numbers.value, anys.other, numbers.id());

const o = nested("a");
console.log(o.inner.f(), o.inner.extra, o.g(), o.opt, o.plan);
o.opt = { f: () => "z", extra: [4] };
console.log(o.opt?.f(), o.opt?.extra);

console.log(filled({ id: () => 7, count: null }), filled({ id: () => 8, count: 1, plan: "own" }));
const { plan } = arrow();
console.log(plan);

async function main() {
  const [a, b] = [await later(1), await later(2)];
  console.log(a.id(), a.plan, b.id(), b.plan);
}
main();
