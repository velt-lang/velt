function numbers() {
  const a = () => b();
  const b = () => c();
  const c = () => d();
  const d = () => k;
  try {
    console.log(a());
  } catch (e) {
    console.log("early", e instanceof ReferenceError);
  }
  const k = 1;
  console.log(a(), b(), d());
}

function strings() {
  const first = () => "<" + second() + ">";
  const second = () => third().toUpperCase();
  const third = () => word;
  try {
    first();
    console.log("not reached");
  } catch (e) {
    console.log("early", e instanceof ReferenceError);
  }
  const word = "velt";
  console.log(first());
}

function withParams() {
  const add = (x) => twice(x) + 1;
  const twice = (x) => scale(x) * 2;
  const scale = (x) => x * factor;
  try {
    add(1);
  } catch (e) {
    console.log("early", e instanceof ReferenceError);
  }
  const factor = 10;
  console.log(add(1), add(2));
}

function inLoop() {
  for (let i = 0; i < 2; i++) {
    const a = () => b();
    const b = () => n + i;
    if (i === 1) {
      try {
        a();
      } catch (e) {
        console.log("early in", i);
      }
    }
    const n = 100;
    console.log(a());
  }
}

numbers();
strings();
withParams();
inLoop();
