// The Node twin of tests/golden/lang/any_call_in_typed_closure.velt (the same program without its types).
function boom(n) {
  if (n > 5) throw new Error("e" + n);
  return true;
}
function call(f) {
  try {
    console.log(f());
  } catch (e) {
    console.log("caught " + e);
  }
}
class Emitter {
  handlers = [];
  on(f) {
    this.handlers.push(f);
  }
  emit(n) {
    for (const h of this.handlers){
      try {
        h(n);
      } catch (e) {
        console.log("handler " + e);
      }
    }
  }
}
function twice(f) {
  return f(1) + f(2);
}
async function main() {
  const a = {
    g: boom
  };
  call(()=>a.g(1));
  call(()=>a.g(9));
  const e = new Emitter();
  e.on((n)=>{
    a.g(n);
    console.log("ran " + n);
  });
  e.emit(2);
  e.emit(8);
  const v = {};
  v.render = (n)=>`<${a.g(n)}>`;
  try {
    console.log(v.render(3));
    console.log(v.render(7));
  } catch (x) {
    console.log("render " + x);
  }
  call(()=>{
    let last = null;
    call(()=>{
      last = a.g(6);
      return last;
    });
    return a.g(10);
  });
  const later = async (n)=>a.g(n);
  try {
    console.log(await later(4));
    console.log(await later(11));
  } catch (x) {
    console.log("later " + x);
  }
  console.log(twice((n)=>n * 2));
}
main();
