// Overload sets whose signatures take optional and rest parameters, and casts between them (#5461).
function sig(t) { return t; }
const f = function (i, name) { return i; };
const r = ((h, ...r) => typeof h === 'string' ? h + r.join('-') : h + r.length);
const s = r;
console.log(s('a', 1, 2), s(5, 'x', 'y'), s('b'));
const t = r;
console.log(t('a', 1, 2), t(5, 'x', 'y'), t('b'));
const ua = r;
const v = ua;
console.log(v('a', 1, 2), v(5, 'x', 'y'), v('b'));
const w = r;
console.log(w('a'), w(1, 'k'));
function sg(t, ...r) { return typeof t === 'number' ? t : t + r.length; }
const g0 = sg;
console.log(g0(6), g0('x', 1, 2), g0(6, 'o'));
const h0 = sg;
console.log(h0(6), h0('x', 1, 2), h0(6, 'o'));
const f9 = (t, o) => t + (o ?? '').length;
console.log(f9(1), f9(1, 'ab'));
const one9 = f9;
console.log(one9(1), one9(1, "ab"));
