class Box {
  n = 0;
  names = ["a"];
  match(arms) {
    const before = this.n;
    const text = arms.ready(before);
    return `${text} ${before} -> ${this.n} ${this.names.join()}`;
  }
  /** Reads what the closure may put in the place of what was there. */
  around(arms) {
    const names = this.names;
    arms.run();
    return `${names.join()} then ${this.names.join()}`;
  }
  bump() {
    this.n += 1;
    this.names.push(`b${this.n}`);
  }
  rename() {
    this.names = ["new"];
  }
  async again() {
    this.bump();
    await null;
    this.bump();
  }
  async look() {
    return this.n;
  }
}
class State {
  value;
  tries = 0;
  constructor(value) {
    this.value = value;
  }
  match(arms) {
    return arms.ready(this.value, () => {
    }) + this.tries;
  }
  async refresh(next) {
    this.tries += 1;
    await null;
    this.value = next;
  }
}
class Held {
  n = 0;
  again = async () => {
    this.n += 1;
  };
  with(arms) {
    arms.run();
    return this.n;
  }
}
const take = (f) => {
  f();
  return "x";
};
const kept = [];
const make = () => {
  const box = new Box();
  return () => box.match({
    ready: (n) => take(() => {
      void box.again();
    })
  });
};
async function main() {
  const box = new Box();
  console.log(
    box.match({
      ready: () => {
        box.bump();
        return "direct";
      }
    })
  );
  console.log(box.match({ ready: () => take(() => box.bump()) }));
  console.log(
    box.match({
      ready: () => take(() => {
        void box.look();
      })
    })
  );
  console.log(
    box.match({
      ready: () => take(() => {
        void box.again();
      })
    })
  );
  console.log(box.around({ run: () => box.rename() }));
  await null;
  await null;
  console.log(box.n, box.names.join());
  const show = make();
  console.log(show());
  console.log(show());
  const state = new State(["one"]);
  const view = () => state.match({
    ready: (value) => take(() => {
      kept.push(() => {
        void state.refresh([...value, "two"]);
      });
    }) + value.length
  });
  console.log(view());
  kept[0]();
  await null;
  await null;
  console.log(view(), state.value.join());
  const held = new Held();
  console.log(
    held.with({
      run: () => {
        void held.again();
      }
    })
  );
}
main();
