// `h.xs[i] = value` and `h.xs[i]` go by the array `h.xs` was before the value or the index ran, as
// in JavaScript, when a closure handed to a call puts another one there. Each case has a type of
// its own: one whose objects are counted for another reason was right already.
function call(f) {
  return f();
}

class Store {
  xs = [1, 2];
}
function store() {
  const h = new Store();
  const was = h.xs;
  h.xs[0] = call(() => {
    h.xs = [10, 20];
    return 3;
  });
  console.log(was, h.xs);
}

class Add {
  xs = [1, 2];
}
function add() {
  const h = new Add();
  const was = h.xs;
  h.xs[1] += call(() => {
    h.xs = [30, 40];
    return 5;
  });
  console.log(was, h.xs);
}

class Rows {
  rows = [[1], [2]];
}
function nested() {
  const h = new Rows();
  const was = h.rows;
  h.rows[1] = [
    call(() => {
      h.rows = [[7], [8]];
      return 9;
    }),
  ];
  console.log(was, h.rows);
}

function read(h) {
  const swap = () => {
    h.xs = [h.xs[0] + 100, h.xs[1] + 100];
    return 1;
  };
  console.log(h.xs[call(swap)]);
  console.log(h.xs);
}

function at(h) {
  const was = h.ys;
  h.ys[
    call(() => {
      h.ys = [50, 60];
      return 1;
    })
  ] = 0;
  console.log(was, h.ys);
}

class Beside {
  xs = [1, 2];
}
function beside() {
  const h = new Beside();
  const swap = () => {
    h.xs = [70, 80];
    return 4;
  };
  const put = () => {
    h.xs[0] = call(swap);
  };
  const was = h.xs;
  put();
  console.log(was, h.xs);
}

class Same {
  xs = [1, 2];
}
function same() {
  const h = new Same();
  const grow = (n) => {
    h.xs.push(n);
    return h.xs.length;
  };
  for (let i = 0; i < 3; i++) {
    h.xs[i] = call(() => grow(i));
  }
  console.log(h.xs);
}

store();
add();
nested();
read({ xs: [1, 2] });
at({ ys: [1, 2] });
beside();
same();
