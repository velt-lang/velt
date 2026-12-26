// A task is a call here.
class View {
  constructor(attrs) {
    this.attrs = attrs;
  }

  press() {
    const f = this.attrs.get("onPress");
    return typeof f === "function" ? f(1) : null;
  }
}
const spawn = (p) => p;
const work = async (f) => f(1);
const text = async (f) => f(2);
const kind = async (v) => typeof v;
const waiting = [];
const view = new View(
  new Map([
    ["onPress", async () => {
      waiting.push("pressed");
      await null;
    }],
  ]),
);
const pressed = view.press();
console.log(await spawn(work((n) => n + 1)), await spawn(text((n) => `n${n}`)));
await pressed;
console.log(waiting, await spawn(kind({ a: 1 })));
