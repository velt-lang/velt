//! The twin of bench/bench.velt: the crate called from Rust, rendering a document `n` times as
//! native/cmark renders it (into a `String` of its own each time).
//!
//! cargo run --release -- <file> <n>

use pulldown_cmark::{html, Options, Parser};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let doc = std::fs::read_to_string(&args[1]).expect("the document");
    let n: usize = args[2].parse().expect("a count");
    let mut bytes = 0;
    for _ in 0..n {
        let mut out = String::with_capacity(doc.len() + doc.len() / 2);
        html::push_html(&mut out, Parser::new_ext(&doc, Options::empty()));
        bytes += out.len();
    }
    println!("{n} renders, {bytes} bytes of HTML");
}
