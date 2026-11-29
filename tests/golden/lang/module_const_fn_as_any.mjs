// Node twin of module_const_fn_as_any.velt.
class Boom extends Error {}

async function plusA(x) {
  return x + 2;
}

function twice(x) {
  return x * 2;
}

const named = plusA;
const typed = async (x) => x + 1;
const viaConst = typed;
const arrow = async (x) => x + 1;
const declared = async (x) => x + 10;
const resolved = (x) => Promise.resolve(x + 20);
const toUnknown = async (x) => x + 30;
const expr = async function (x) {
  return x + 40;
};
const throwing = async (x) => {
  throw new Boom("boom " + String(x));
};
const noArgs = async () => 60;
const nothing = async (x) => {};
const sync = (x) => x * 3;
const syncNamed = twice;

const holder = { f: async (x) => x + 70, g: plusA };

class Box {
  f = async (x) => x + 80;
  g = plusA;
}

const list = [async (x) => x + 90, plusA];

async function run() {
  console.log(await named(1), await viaConst(1), await arrow(1), await declared(1));
  console.log(await resolved(1), await toUnknown(1), await expr(1), await noArgs());
  console.log(await nothing(1), sync(2), syncNamed(3));
  try {
    await throwing(5);
  } catch (e) {
    console.log("caught", e instanceof Boom, e.message);
  }
  const pending = throwing(6);
  console.log("not awaited yet");
  try {
    await pending;
  } catch (e) {
    console.log("caught later", e.message);
  }
  console.log(await holder.f(1), await holder.g(1), await new Box().f(1), await new Box().g(1));
  console.log(await list[0](1), await list[1](1));
  console.log(typeof arrow, typeof arrow(1));
  console.log(viaConst === typed, named === plusA, syncNamed === twice);
}

run();
