// As `const_second_name_calls`, a callback that uses both names, in code that belongs to no
// function: a class's field initializers and `static` blocks, and next to them a method of an object
// literal and a default parameter.
let made = 0;
const text = (s) => `${s} ${"-".repeat(20)} ${made++}`;
let held = [];
// Fills memory given back too early.
const churn = () => {
  held = [];
  for (let i = 0; i < 12; i++) {
    held.push(text("c"));
  }
};

function run(f) {
  f();
}

                                                             

class ArrowHolder {
  go = (xs) => {
    const w = xs[0];
    [1].forEach(() => {
      const b = xs[0].b;
      const l = xs[0].l;
      w.b = new Uint8Array([2]);
      w.l = [text("new")];
      churn();
      console.log("arrow", b[0], l.join());
    });
  };
}

new ArrowHolder().go([{ b: new Uint8Array([1]), l: [text("a")], arrowId: 1 }]);

                                                                         

class StaticFieldHolder {
  static go = (xs) => {
    const w = xs[0];
    run(() => {
      [1].forEach(() => {
        const b = xs[0].b;
        const l = xs[0].l;
        w.b = new Uint8Array([2]);
        w.l = [text("new")];
        churn();
        console.log("staticField", b[0], l.join());
      });
    });
  };
}

StaticFieldHolder.go([{ b: new Uint8Array([1]), l: [text("a")], staticFieldId: 1 }]);

                                                             

class BlockHolder {
  static {
    const xs = [{ b: new Uint8Array([1]), l: [text("a")], blockId: 1 }];
    const w = xs[0];
    [1].forEach(() => {
      const b = xs[0].b;
      const l = xs[0].l;
      w.b = new Uint8Array([2]);
      w.l = [text("new")];
      churn();
      console.log("block", b[0], l.join());
    });
  }
}

new BlockHolder();

                                                                         

class FieldObjectHolder {
  ops = {
    go: (xs) => {
      const w = xs[0];
      run(() => {
        const b = xs[0].b;
        const l = xs[0].l;
        w.b = new Uint8Array([2]);
        w.l = [text("new")];
        churn();
        console.log("fieldObject", b[0], l.join());
      });
    },
  };
}

new FieldObjectHolder().ops.go([{ b: new Uint8Array([1]), l: [text("a")], fieldObjectId: 1 }]);

                                                               
const literal = {
  go(xs) {
    const w = xs[0];
    run(() => {
      const b = xs[0].b;
      const l = xs[0].l;
      w.b = new Uint8Array([2]);
      w.l = [text("new")];
      churn();
      console.log("method", b[0], l.join());
    });
  },
};
literal.go([{ b: new Uint8Array([1]), l: [text("a")], methodId: 1 }]);

                                                             

function param(
  xs,
  go = () => {
    const w = xs[0];
    run(() => {
      const b = xs[0].b;
      const l = xs[0].l;
      w.b = new Uint8Array([2]);
      w.l = [text("new")];
      churn();
      console.log("param", b[0], l.join());
    });
  },
) {
  go();
}

param([{ b: new Uint8Array([1]), l: [text("a")], paramId: 1 }]);
