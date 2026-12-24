// Node twin of throws_fn_type_chain.velt.
class End extends Error {
}
function f0(g) {
  return f1(() => {
    try {
      return g() + 1;
    } catch (e) {
      const x = e;
      throw x;
    }
  });
}
function f1(g) {
  return f2(() => {
    try {
      return g() + 1;
    } catch (e) {
      const x = e;
      throw x;
    }
  });
}
function f2(g) {
  return f3(() => {
    try {
      return g() + 1;
    } catch (e) {
      const x = e;
      throw x;
    }
  });
}
function f3(g) {
  return f4(() => {
    try {
      return g() + 1;
    } catch (e) {
      const x = e;
      throw x;
    }
  });
}
function f4(g) {
  return f5(() => {
    try {
      return g() + 1;
    } catch (e) {
      const x = e;
      throw x;
    }
  });
}
function f5(g) {
  return f6(() => {
    try {
      return g() + 1;
    } catch (e) {
      const x = e;
      throw x;
    }
  });
}
function f6(g) {
  return f7(() => {
    try {
      return g() + 1;
    } catch (e) {
      const x = e;
      throw x;
    }
  });
}
function f7(g) {
  return f8(() => {
    try {
      return g() + 1;
    } catch (e) {
      const x = e;
      throw x;
    }
  });
}
function f8(g) {
  return f9(() => {
    try {
      return g() + 1;
    } catch (e) {
      const x = e;
      throw x;
    }
  });
}
function f9(g) {
  return f10(() => {
    try {
      return g() + 1;
    } catch (e) {
      const x = e;
      throw x;
    }
  });
}
function f10(g) {
  return f11(() => {
    try {
      return g() + 1;
    } catch (e) {
      const x = e;
      throw x;
    }
  });
}
function f11(g) {
  return g();
}
try {
  console.log(
    f0(() => {
      throw new End("e");
    })
  );
} catch (e) {
  console.log("caught", e instanceof End);
}
console.log(f0(() => 1));
