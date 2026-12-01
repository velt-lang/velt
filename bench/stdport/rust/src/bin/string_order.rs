// The order of strings by UTF-16 code units: the same program as bench/stdport/string_order.velt,
// with the runtime's code (velt_rt `str/order.rs`, `velt_rt_str_cmp`) over `str`'s bytes.
use std::cmp::Ordering;
use std::hint::black_box;

const SHORT: [&str; 12] = [
    "apple", "apply", "ape", "", "banana", "band", "ban", "cherry", "chess", "date", "z", "Zed",
];
const LONG: [&str; 8] = [
    "src/components/layout/header/navigation.tsx",
    "src/components/layout/header/navigator.tsx",
    "src/components/layout/header/logo.tsx",
    "src/components/layout/footer/index.tsx",
    "src/components/layout/footer/index.ts",
    "src/components/list/virtual/window.tsx",
    "docs/internals/contracts/async.md",
    "docs/internals/contracts/strings.md",
];
const WIDE: [&str; 8] = [
    "résumé",
    "resume",
    "москва",
    "мост",
    "中文字",
    "中国",
    "łódź",
    "あい",
];
const HIGH: [&str; 8] = ["😀a", "～", "😀", "a😀", "a～", "\u{E000}x", "𝒳", "ｚ"];

#[inline(never)]
fn compare(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let n = a.len().min(b.len());
    let Some(i) = mismatch(&a[..n], &b[..n]) else {
        return a.len().cmp(&b.len());
    };
    let (x, y) = (a[i], b[i]);
    if x.max(y) < 0xF0 || x.min(y) < 0xED {
        return x.cmp(&y);
    }
    // Both sides start a code point at `i`: in UTF-8 (no lone surrogates) its units decide.
    let units = |s: &[u8]| {
        let c = std::str::from_utf8(&s[i..])
            .unwrap()
            .chars()
            .next()
            .unwrap();
        let mut u = [0u16; 2];
        c.encode_utf16(&mut u);
        u
    };
    units(a).cmp(&units(b))
}

fn mismatch(a: &[u8], b: &[u8]) -> Option<usize> {
    let n = a.len();
    let word = |s: &[u8], at: usize| u64::from_le_bytes(s[at..at + 8].try_into().unwrap());
    let differ = |at: usize| {
        let d = word(a, at) ^ word(b, at);
        (d != 0).then(|| at + (d.trailing_zeros() / 8) as usize)
    };
    if n < 8 {
        return (0..n).find(|&j| a[j] != b[j]);
    }
    let mut i = 0;
    while i + 8 <= n {
        if let Some(k) = differ(i) {
            return Some(k);
        }
        i += 8;
    }
    if i < n {
        return differ(n - 8);
    }
    None
}

fn next(seed: &mut u64, n: u64) -> u64 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (*seed >> 33) % n
}

fn rounds(words: &[&str], count: usize) -> i64 {
    let mut seed = 2196;
    let list: Vec<String> = (0..1024)
        .map(|_| words[next(&mut seed, words.len() as u64) as usize].to_string())
        .collect();
    let mut sum = 0i64;
    for round in 0..count {
        for i in 0..1024 {
            let j = (i * 7 + round) % 1024;
            let (a, b) = (black_box(&list[i]), black_box(&list[j]));
            sum += compare(a, b) as i64 * 3 + i64::from(compare(a, b) == Ordering::Less);
        }
    }
    sum
}

fn main() {
    println!(
        "{} {} {} {}",
        rounds(&SHORT, 732),
        rounds(&LONG, 732),
        rounds(&WIDE, 732),
        rounds(&HIGH, 732)
    );
    let mut seed = 4711;
    let mut list: Vec<String> = Vec::new();
    for _ in 0..100000 {
        let w: &[&str] = match next(&mut seed, 3) {
            0 => &SHORT,
            1 => &LONG,
            _ => &WIDE,
        };
        let word = w[next(&mut seed, w.len() as u64) as usize];
        list.push(format!("{word}{}", next(&mut seed, 5000)));
    }
    list.sort_by(|a, b| compare(a, b));
    let mut sum = 0i64;
    for s in &list {
        sum = (sum * 31 + s.encode_utf16().count() as i64) % 1000003;
    }
    println!("{sum}");
}
