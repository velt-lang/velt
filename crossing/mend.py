B='/home/user/branches/r7748/crates/velt_sema/src/'
D=B+'ownership/local_async/'
def sub(f,pairs):
    s=open(f).read()
    for a,b in pairs:
        assert s.count(a)==1,(f,s.count(a),a[:60]); s=s.replace(a,b)
    open(f,'w').write(s)
sub(D+'why.rs',[
("    pub depth: u8,\n    /// `shared(...)` of a value","""    pub depth: u8,
    /// How many of those calls, counted from the last, are in std: the path leaves such a function
    /// for a call in std again, and never for one in a package ([`Why::step`]).
    pub std_calls: u8,
    /// `shared(...)` of a value"""),
("            depth: 0,\n            in_value: false,","            depth: 0,\n            std_calls: 0,\n            in_value: false,"),
("""    /// `self`, followed from a node to a value flowing into it: `into_ret` when that value is
    /// what a function returns (the path enters the function from its call), `site` the call""","""    /// `self`, followed from a node to a value flowing into it: `into_ret` when that value is
    /// what a function returns (the path enters the function from its call), and then whether that
    /// call is in std; `site` the call"""),
("    /// what the program passes to it across too.\n    pub(super) fn step(self, into_ret: bool, site: Site) -> Option<Why> {","""    /// what the program passes to it across too. So with a helper of std's that std and a package
    /// both call: entered from std's call, it is not left at the package's (`std_calls`). A package's
    /// `list.includes(x)` takes the object behind a `Proxy` by the function that std takes it by where
    /// it reads one.
    pub(super) fn step(self, into_ret: Option<bool>, site: Site) -> Option<Why> {"""),
("            Some((_, Home::Program)) => return None,\n","            Some((_, Home::Program)) => return None,\n            Some((_, Home::Package)) if self.std_calls > 0 => return None,\n"),
("                depth: self.depth.saturating_sub(1),\n","                depth: self.depth.saturating_sub(1),\n                std_calls: self.std_calls.saturating_sub(1),\n"),
("""        Some(match into_ret && w.library {
            true => Why {
                depth: w.depth.saturating_add(1),
                ..w
            },
            false => w,
        })""","""        Some(match into_ret {
            Some(by_std) if w.library => Why {
                depth: w.depth.saturating_add(1),
                std_calls: match by_std {
                    true => w.std_calls.saturating_add(1),
                    false => 0,
                },
                ..w
            },
            _ => w,
        })"""),
("            true => Why { depth: 1, ..self },","            true => Why {\n                depth: 1,\n                std_calls: 0,\n                ..self\n            },"),
("via, depth, in_value,","via, depth, std_calls, in_value,"),
])
sub(D+'graph/mod.rs',[
("            depth: 0,\n","            depth: 0,\n            std_calls: 0,\n"),
("    pub scrutinees: u32,\n","    pub scrutinees: u32,\n    /// The function each [`Node::Scrut`] is in.\n    pub matched_in: FxHashMap<usize, DefId>,\n"),
])
sub(D+'graph/bind.rs',[("                let n = self.g.node(Node::Scrut(k), scrutinee.ty);\n","                let n = self.g.node(Node::Scrut(k), scrutinee.ty);\n                self.g.matched_in.insert(n, self.d);\n")])
for f in ['call_sites.rs','module_installs.rs']:
    s=open(D+f).read(); s=s.replace("w.step(false, ","w.step(None, "); open(D+f,'w').write(s)
sub(D+'mod.rs',[
("""                        if let Some(w) = w.step(matches!(g.nodes[m], Node::Ret(_)), site) {
""","""                        // The call that gives `m` is where it is passed on, or in the code of `n`.
                        let into_ret = matches!(g.nodes[m], Node::Ret(_)).then(|| match site {
                            Some((_, home)) => home == Home::Std,
                            None => owner(g, n).is_some_and(|d| home_of(cx, d) == Some(Home::Std)),
                        });
                        // By a field or a variable of other code the path leaves the call it was in.
                        let stays =
                            into_ret.is_some() || site.is_some() || in_one_function(g, m, n);
                        let w = match stays {
                            true => w,
                            false => Why { std_calls: 0, ..w },
                        };
                        if let Some(w) = w.step(into_ret, site) {
"""),
("                    for &i in caps {\n                        self.set(i, f, why);","                    let why = why.map(|w| Why { std_calls: 0, ..w });\n                    for &i in caps {\n                        self.set(i, f, why);"),
("if let Some(w) = w.step(false, site) {\n                    self.hits","if let Some(w) = w.step(None, site) {\n                    self.hits"),
("(f == CROSSES && t != ty, w.step(false, site))","(f == CROSSES && t != ty, w.step(None, site))"),
("                self.shared[n] = Some(w);\n","                self.shared[n] = Some(Why { std_calls: 0, ..w });\n"),
("""                let package = old.std && !new.std;
                if whole || handed || shallower || package {
                    self.why[n] = Some(Why {
                        std: old.std && new.std,
""","""                let package = old.std && !new.std;
                // And one that may leave for a package's call where the other may not.
                let leaves = old.library && new.library && new.std_calls < old.std_calls;
                if whole || handed || shallower || package || leaves {
                    self.why[n] = Some(Why {
                        std: old.std && new.std,
                        std_calls: old.std_calls.min(new.std_calls),
"""),
("/// In [`Propagation::work`]: a node that crosses","""/// The function whose code node `n` is of, where it is of one.
fn owner(g: &Graph, n: usize) -> Option<DefId> {
    match g.nodes[n] {
        Node::Local(d, _) | Node::Ret(d) => Some(d),
        Node::Dyn(k) => Some(g.dynamic[k as usize].owner),
        Node::Scrut(_) => g.matched_in.get(&n).copied(),
        _ => None,
    }
}

fn in_one_function(g: &Graph, a: usize, b: usize) -> bool {
    owner(g, a).is_some_and(|d| owner(g, b) == Some(d))
}

fn home_of(cx: &Ctx, d: DefId) -> Option<Home> {
    cx.try_fn(d).map(|i| Home::of(cx, i.module))
}

/// In [`Propagation::work`]: a node that crosses"""),
])
sub(B+'units/codec/unit.rs',[(r'b"vunit\x00\x00\xc9"',r'b"vunit\x00\x00\xcc"')])
