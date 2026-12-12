// The Node twin of tests/golden/std/json_replacer_any_member_time.velt.
class Kid {
  constructor(n) {
    this.name = n;
  }
}

class Holder {
  constructor(l, d) {
    this.list = l;
    this.data = d;
  }
}

class State {
  n = 1;
  runs = 0;
  log = [];
}

function emptied() {
  const list = [new Kid("a"), new Kid("b"), new Kid("c")];
  const h = new Holder(list, {});
  const box = { list: list };
  return JSON.stringify(box, (k, v) => {
    if (k === "0") {
      h.list.length = 0;
    }
    return v;
  });
}

function renamed() {
  const kid = new Kid("a");
  const box = { kid: kid, n: 1 };
  return JSON.stringify(box, (k, v) => {
    if (k === "") {
      kid.name = "changed";
    }
    return v;
  });
}

function deleted() {
  const data = { a: 1, b: 2, c: 3 };
  const h = new Holder([], data);
  const box = { data: data };
  return JSON.stringify(box, (k, v) => {
    if (k === "a") {
      delete h.data["b"];
    }
    return v;
  });
}

function order() {
  const st = new State();
  const top = {
    a: {
      get x() {
        st.log.push("get x");
        return 1;
      },
      y: 2,
    },
    b: 3,
  };
  const text = JSON.stringify(top, (k, v) => {
    st.log.push(k === "" ? "replacer (root)" : `replacer ${k}`);
    return v;
  });
  return `${text} ${st.log.join(" | ")}`;
}

function late() {
  const st = new State();
  const top = {
    a: {
      get v() {
        st.runs++;
        return st.n;
      },
    },
  };
  const text = JSON.stringify(top, (k, v) => {
    if (k === "") {
      st.n = 5;
    }
    return v;
  });
  return `${text}, getter ran ${st.runs} time(s)`;
}

function replaced() {
  const st = new State();
  const top = {
    a: {
      get v() {
        st.runs++;
        return st.n;
      },
    },
  };
  const text = JSON.stringify(top, (k, v) => {
    return k === "a" ? "gone" : v;
  });
  return `${text}, getter ran ${st.runs} time(s)`;
}

console.log(emptied());
console.log(renamed());
console.log(deleted());
console.log(order());
console.log(late());
console.log(replaced());
