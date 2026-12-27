p='/home/user/branches/r7748/crates/velt_sema/src/ownership/local_async/mod.rs'; s=open(p).read()
s=s.replace('''    eprintln!("pass: {} roots''','''    if !shown.is_empty() {
        let want = std::env::var("VT").unwrap_or_default();
        for n in 0..g.nodes.len() {
            if p.flags[n] & CROSSES == 0 || !g.inflows[n].iter().any(|(t, _)| cx.display(*t) == want) { continue; }
            eprintln!("== INFLOW {}", node(n));
            let mut m = n;
            for _ in 0..60 {
                eprintln!("{}", node(m));
                for (from, file, line, new, w) in &p.trace[m] {
                    eprintln!("      {file}:{line} new={new} from={} {:?}", if *from == usize::MAX { "-".to_string() } else { from.to_string() }, why(w));
                }
                match p.trace[m].first() { Some(t) if t.0 != usize::MAX => m = t.0, _ => break }
            }
        }
    }
    eprintln!("pass: {} roots''')
open(p,'w').write(s)
