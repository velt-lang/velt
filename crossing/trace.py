import re,sys
D='/home/user/branches/r7748/crates/velt_sema/src/ownership/local_async/'
p=D+'as_error.rs'; s=open(p).read()
for f in ['flow','flow_from','flow_into']:
    s=s.replace(f'    pub(super) fn {f}(\n',f'    #[track_caller]\n    pub(super) fn {f}(\n')
open(p,'w').write(s)
p=D+'mod.rs'; s=open(p).read()
s=s.replace("    fn set(&mut self, n: usize, f: u8, why: Option<Why>) {","    #[track_caller]\n    fn set(&mut self, n: usize, f: u8, why: Option<Why>) {")
s=s.replace("    fn put(&mut self, n: usize, f: u8, why: Option<Why>) {\n","    #[track_caller]\n    fn put(&mut self, n: usize, f: u8, why: Option<Why>) {\n        if f == CROSSES && self.trace[n].len() < 12 {\n            let l = std::panic::Location::caller();\n            let new = self.flags[n] & CROSSES == 0;\n            self.trace[n].push((self.cur, l.file().rsplit('/').next().unwrap_or(\"\").to_string(), l.line(), new, why));\n        }\n")
s=s.replace("    by_type: bool,\n}\n\nimpl Propagation","    by_type: bool,\n    cur: usize,\n    trace: Vec<Vec<(usize, String, u32, bool, Option<Why>)>>,\n}\n\nimpl Propagation")
s=s.replace("            by_type: false,\n","            by_type: false,\n            cur: usize::MAX,\n            trace: vec![vec![]; g.nodes.len()],\n",1)
s=s.replace("        while let Some((n, f)) = self.work.pop() {\n","        while let Some((n, f)) = self.work.pop() {\n            self.cur = n;\n",1)
i=s.index("    fn run(&mut self"); j=s.index("    /// A crossing node's value takes what it reaches with it")
body=s[i:j]; k=body.rindex("        }\n    }\n"); body=body[:k]+"        }\n        self.cur = usize::MAX;\n    }\n"+body[k+len("        }\n    }\n"):]
s=s[:i]+body+s[j:]
s=s.replace("    let leaves = !p.roots.is_empty()","    if std::env::var_os(\"VT\").is_some() {\n        trace(cx, &g, &p);\n    }\n    let leaves = !p.roots.is_empty()",1)
s+='''
fn trace(cx: &Ctx, g: &Graph, p: &Propagation) {
    let name = |d: DefId| cx.try_fn(d).map(|i| i.name.clone()).unwrap_or_default();
    let node = |n: usize| {
        let of = match g.nodes[n] {
            Node::Lit(d) | Node::Ret(d) | Node::Global(d) => name(d),
            Node::Local(d, l) => match &cx.defs[d.0 as usize] {
                Some(Def::Fn(f)) => format!("{} . {}", f.name, f.body.locals[l.0 as usize].name),
                _ => name(d),
            },
            _ => String::new(),
        };
        format!("#{n} {:?} [{of}] : {}", g.nodes[n], cx.display(g.tys[n]))
    };
    let why = |w: &Option<Why>| w.map(|w| format!("{:?} at {:?} lib={} std={} inlib={} depth={} via={:?} dyn={}", w.boundary, w.span, w.library, w.std, w.in_library, w.depth, w.via.map(|t| cx.display(t)), w.made_dyn.is_some()));
    let mut shown = rustc_hash::FxHashSet::default();
    for (n, x) in g.nodes.iter().enumerate() {
        let Node::Lit(c) = *x else { continue };
        if p.flags[n] & CROSSES == 0 || cx.try_fn(c).is_some_and(|i| cx.scopes[i.module].is_library) {
            continue;
        }
        eprintln!("== LIT {} {:?}", node(n), why(&p.why[n]));
        let mut work = vec![(0, n)];
        while let Some((d, n)) = work.pop() {
            if d > 60 || !shown.insert(n) {
                continue;
            }
            eprintln!("{d} {}", node(n));
            for (from, file, line, new, w) in &p.trace[n] {
                eprintln!("      {file}:{line} new={new} from={} {:?}", if *from == usize::MAX { "-".to_string() } else { from.to_string() }, why(w));
            }
            let last = p.trace[n].iter().rev().filter(|t| t.0 != usize::MAX).map(|t| t.0);
            for m in last { work.push((d + 1, m)); }
        }
    }
    for (t, w) in p.roots.iter().filter(|(_, w)| !w.library).take(80) {
        eprintln!("root {} {:?}", cx.display(*t), why(&Some(*w)));
    }
    std::process::exit(3);
}
'''
open(p,'w').write(s)
