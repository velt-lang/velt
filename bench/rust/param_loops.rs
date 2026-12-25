// bench/param_loops.velt in Rust.
fn sieve(n: f64) -> f64 {
    let mut flags = vec![];
    let mut i = 0.0;
    while i <= n {
        flags.push(true);
        i += 1.0;
    }
    let mut count = 0.0;
    let mut i = 2;
    while i as f64 <= n {
        if flags[i] {
            count += 1.0;
            let mut j = i * 2;
            while j as f64 <= n {
                flags[j] = false;
                j += i;
            }
        }
        i += 1;
    }
    count
}

fn dot(a: &[f64], b: &[f64], n: usize) -> f64 {
    let mut s = 0.0;
    for i in 0..n {
        s += a[i] * b[i];
    }
    s
}

fn fill(n: usize, k: f64) -> Vec<f64> {
    let mut out = vec![];
    for i in 0..n {
        out.push(i as f64 * k);
    }
    out
}

fn main() {
    let mut primes = 0.0;
    for _ in 0..20 {
        primes += sieve(1000000.0);
    }
    let a = fill(1000, 1.0);
    let mut sum = 0.0;
    for _ in 0..20000 {
        sum += dot(&a, &a, 1000);
    }
    println!("{} {} {}", primes, sum, a.len());
}
