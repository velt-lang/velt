// The Node twin of tests/golden/std/json_date_tojson_value_of.velt.

class NanDate extends Date {
  valueOf() {
    return NaN;
  }
  toISOString() {
    return "ISO";
  }
}
class FiveDate extends Date {
  valueOf() {
    return 5;
  }
  toISOString() {
    return "ISO";
  }
}
class InfDate extends Date {
  valueOf() {
    return Infinity;
  }
}
console.log(JSON.stringify(new NanDate(0)), JSON.stringify(new FiveDate(NaN)));
console.log(JSON.stringify(new InfDate(0)), JSON.stringify(new FiveDate(NaN).toJSON()));
console.log(JSON.stringify({ d: new NanDate(0), f: new FiveDate(NaN) }));
console.log(JSON.stringify({ d: new NanDate(0) }), JSON.stringify([new InfDate(0)]));
console.log(JSON.stringify(new Date(0)), JSON.stringify(new Date(NaN)), new Date(NaN).toJSON());
