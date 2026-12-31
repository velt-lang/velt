//! The pages in Rust, as the ceiling: the same data and bytes as render/pages.velt.
//!   ssr-cores serve <port> <workers>                xitca-web, one Arc<Data>
//!   ssr-cores scale <page> <threads> <ms>           renders a second, no HTTP
//!   ssr-cores print <page>
use std::fmt::Write;
use std::sync::{Arc, Barrier, OnceLock};
use std::time::{Duration, Instant};
use xitca_web::handler::handler_service;
use xitca_web::http::header::{HeaderValue, CONTENT_TYPE};
use xitca_web::http::WebResponse;
use xitca_web::route::get;
use xitca_web::App;

#[global_allocator]
static HEAP: mimalloc::MiMalloc = mimalloc::MiMalloc;

struct Row {
    id: i64,
    name: String,
    email: String,
    note: String,
    cents: i64,
}

struct Branch {
    label: String,
    children: Vec<Branch>,
}

struct Data {
    rows: Vec<Row>,
    tree: Branch,
}

fn branch_at(level: i64, label: String) -> Branch {
    let mut children = Vec::new();
    if level < 200 {
        let next = level + 1;
        for k in 0..3 {
            children.push(Branch {
                label: format!("Leaf {k} beside the branch of level {next}"),
                children: Vec::new(),
            });
        }
        children.push(branch_at(next, format!("The branch that goes on down at level {next}")));
    }
    Branch { label, children }
}

fn make_data() -> Data {
    let rows = (0..1000)
        .map(|i| Row {
            id: i,
            name: format!("Customer number {i} of the northern region"),
            email: format!("customer.{i}@mail.northern-region.example.com"),
            note: if i % 10 == 3 {
                format!("Asked for \"gift wrap\" & a card <{i}> on the parcel")
            } else {
                format!("Delivered to the front door on day {i}, nothing to add")
            },
            cents: (i * 7919) % 100000,
        })
        .collect();
    Data {
        rows,
        tree: branch_at(0, "The root of the whole deep tree, level 0".to_string()),
    }
}

fn text(out: &mut String, s: &str) {
    // Without a way out, so that the compiler makes vector code of it.
    let special = |b: u8| (b == b'&') | (b == b'<') | (b == b'>') | (b == b'"') | (b == b'\'');
    if s.bytes().fold(0u8, |found, b| found | special(b) as u8) == 0 {
        out.push_str(s);
        return;
    }
    let mut from = 0;
    for (i, b) in s.bytes().enumerate() {
        let name = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            b'\'' => "&#39;",
            _ => continue,
        };
        out.push_str(&s[from..i]);
        out.push_str(name);
        from = i + 1;
    }
    out.push_str(&s[from..]);
}

fn head(out: &mut String, title: &str) {
    out.push_str("<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>");
    out.push_str(title);
    out.push_str("</title><link rel=\"stylesheet\" href=\"/app.css\"></head><body>");
}

fn row(out: &mut String, r: &Row) {
    out.push_str("<tr class=\"row\"><td>");
    let _ = write!(out, "{}", r.id);
    out.push_str("</td><td>");
    text(out, &r.name);
    out.push_str("</td><td>");
    text(out, &r.email);
    out.push_str("</td><td>");
    text(out, &r.note);
    out.push_str("</td><td>");
    let _ = write!(out, "{}.{:02}", r.cents / 100, r.cents % 100);
    out.push_str("</td></tr>");
}

fn small(d: &Data, n: usize) -> String {
    let mut out = String::with_capacity(2048);
    head(&mut out, "Small page");
    out.push_str("<header><h1>Orders</h1><nav><a href=\"/\">Home</a><a href=\"/orders\">Orders</a>");
    out.push_str("<a href=\"/stock\">Stock</a><a href=\"/people\">People</a><a href=\"/help\">Help</a>");
    let _ = write!(out, "</nav></header><main><p>Page {n}</p><table><tbody>");
    for k in 0..3 {
        row(&mut out, &d.rows[(n + k) % 1000]);
    }
    out.push_str("</tbody></table></main></body></html>");
    out
}

fn table(d: &Data) -> String {
    let mut out = String::with_capacity(256 * 1024);
    head(&mut out, "Table");
    out.push_str("<table><thead><tr><th>Id</th><th>Name</th><th>Mail</th><th>Note</th><th>Sum</th></tr></thead><tbody>");
    for r in &d.rows {
        row(&mut out, r);
    }
    out.push_str("</tbody></table></body></html>");
    out
}

fn branch(out: &mut String, b: &Branch) {
    out.push_str(if b.children.is_empty() { "<li><span>" } else { "<li class=\"open\"><span>" });
    text(out, &b.label);
    out.push_str("</span>");
    if !b.children.is_empty() {
        out.push_str("<ul>");
        for c in &b.children {
            branch(out, c);
        }
        out.push_str("</ul>");
    }
    out.push_str("</li>");
}

fn tree(d: &Data) -> String {
    let mut out = String::with_capacity(80 * 1024);
    head(&mut out, "Tree");
    out.push_str("<ul>");
    branch(&mut out, &d.tree);
    out.push_str("</ul></body></html>");
    out
}

fn page(name: &str, d: &Data, n: usize) -> String {
    match name {
        "small" => small(d, n % 1000),
        "table" => table(d),
        _ => tree(d),
    }
}

static DATA: OnceLock<Data> = OnceLock::new();

fn html(name: &str) -> WebResponse {
    let mut res = WebResponse::new(page(name, DATA.get_or_init(make_data), 1).into());
    res.headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    res
}

async fn plain() -> WebResponse {
    WebResponse::new("Hello, World!".into())
}
async fn small_page() -> WebResponse {
    html("small")
}
async fn table_page() -> WebResponse {
    html("table")
}
async fn tree_page() -> WebResponse {
    html("tree")
}

extern "C" {
    fn sched_setaffinity(pid: i32, size: usize, mask: *const u64) -> i32;
}

fn pin_to(core: usize) {
    let mask = [1u64 << core, 0];
    // SAFETY: a mask of 16 bytes, which lives over the call.
    unsafe { sched_setaffinity(0, 16, mask.as_ptr()) };
}

fn scale(name: String, threads: usize, ms: u64) -> f64 {
    let d = Arc::new(make_data());
    let gate = Arc::new(Barrier::new(threads));
    let tasks: Vec<_> = (0..threads)
        .map(|core| {
            let (d, gate, name) = (d.clone(), gate.clone(), name.clone());
            std::thread::spawn(move || {
                pin_to(core);
                let batch = if name == "small" { 64 } else { 1 };
                for i in 0..batch * 50 {
                    std::hint::black_box(page(&name, &d, i));
                }
                gate.wait();
                let begin = Instant::now();
                let mut done = 0;
                while begin.elapsed() < Duration::from_millis(ms) {
                    for i in 0..batch {
                        std::hint::black_box(page(&name, &d, done + i));
                    }
                    done += batch;
                }
                done as f64 / begin.elapsed().as_secs_f64()
            })
        })
        .collect();
    tasks.into_iter().map(|t| t.join().unwrap()).sum()
}

fn main() -> std::io::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    match a[1].as_str() {
        "print" => {
            println!("{}", page(&a[2], &make_data(), 1));
            Ok(())
        }
        "scale" => {
            println!("{:.1}", scale(a[2].clone(), a[3].parse().unwrap(), a[4].parse().unwrap()));
            Ok(())
        }
        _ => App::new()
            .at("/plain", get(handler_service(plain)))
            .at("/small", get(handler_service(small_page)))
            .at("/table", get(handler_service(table_page)))
            .at("/tree", get(handler_service(tree_page)))
            .serve()
            .worker_threads(a[3].parse().unwrap())
            .bind(("127.0.0.1", a[2].parse::<u16>().unwrap()))?
            .run()
            .wait(),
    }
}
