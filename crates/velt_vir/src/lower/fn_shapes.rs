//! `length` and `name` of function values (hir_encodings.md "Function values"): a function value
//! is `{ code, env }` and says nothing else, and a function of one type may be any function of
//! that type. So a read goes by the code, through two glues built last (`Cx::build_fn_tables`),
//! when every function that became a value has its code: a named function's or a closure
//! without captures' thunk, or the code of a closure with captures. Each compares the code with
//! those whose answer is not the default (`0`, `""`). Only a program that reads either, or
//! holds a function in an `any`, has them; nothing is added to a function value. A program that
//! reads either of a function value keeps the identity of function values
//! (`Boxing::fn_identity`), so the read looks through a wrapper at what it stands for.

use velt_common::Span;
use velt_sema::hir::{self, DefId, FloatTy, TyId, TyKind};

use super::any_member::ST_OK;
use super::glue::Glue;
use super::kinds::ThunkKind;
use super::operand::proj;
use super::{cfunc, cint, Cx, FnLower, ScopeKind, Work};
use crate::vir::{self, BinOp, Callee, FuncId, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// What `console.log` calls a function, by its kind: plain, `async`, a generator, both.
const KINDS: [&str; 4] = [
    "Function",
    "AsyncFunction",
    "GeneratorFunction",
    "AsyncGeneratorFunction",
];

/// The function whose value has the code of `work`, if `work` is such code.
fn value_def(work: &Work) -> Option<(DefId, bool)> {
    match work {
        Work::Checked(w)
        | Work::Read(w)
        | Work::ReadOwn(w)
        | Work::ByMode(w)
        | Work::Deferred(w) => value_def(w),
        Work::Thunk(ThunkKind::Env(_), d, _) => Some((*d, true)),
        Work::Thunk(ThunkKind::Closure(_), d, _) | Work::Fn(d, _) | Work::Frozen(d, _, _, _, _) => {
            Some((*d, false))
        }
        _ => None,
    }
}

/// The type arguments of the function whose code `work` is ([`value_def`]).
fn value_args(work: &Work) -> &[TyId] {
    match work {
        Work::Checked(w)
        | Work::Read(w)
        | Work::ReadOwn(w)
        | Work::ByMode(w)
        | Work::Deferred(w) => value_args(w),
        Work::Thunk(_, _, args) | Work::Fn(_, args) | Work::Frozen(_, args, ..) => args,
        _ => &[],
    }
}

impl Cx<'_> {
    /// The glue `g` (`FnLength` or `FnName`), built last.
    fn fn_table(&mut self, g: Glue) -> FuncId {
        let id = self.find_fn_table(g);
        super::record::called(id);
        id
    }

    fn find_fn_table(&mut self, g: Glue) -> FuncId {
        let unit = self.intern(TyKind::Unit);
        self.fn_table_of(g, unit)
    }

    /// The glue `g` of type `ty`, built last.
    pub(super) fn fn_table_of(&mut self, g: Glue, ty: TyId) -> FuncId {
        let work = Work::Glue(g, ty);
        if let Some(&f) = self.work_map.get(&work) {
            return f;
        }
        let f = FuncId(self.funcs.len() as u32);
        self.funcs.push(None);
        self.work_map.insert(work.clone(), f);
        self.fn_tables.push((f, work));
        f
    }

    /// Build the glues of [`Self::fn_table`]; everything else is built by now.
    pub(super) fn build_fn_tables(&mut self) {
        for (fid, work) in std::mem::take(&mut self.fn_tables) {
            self.build_now(fid, &work);
        }
    }

    /// The functions that give the default of parameter `i`, of type `ty`, of the arrows that
    /// have one a call through `any` fills in (`Program::arrow_defaults`). Not where the arrows are:
    /// a line added above one is no other answer.
    pub(super) fn arrow_defaults(&mut self, i: u32, ty: TyId) -> Vec<DefId> {
        super::record::answer("arrow_defaults", (i, ty), |o| {
            let all = self.hir.arrow_defaults().all(o);
            let ty = self.canon(ty);
            (all.iter().filter(|(_, k, _)| *k == i))
                .filter(|(.., e)| {
                    let ret = self.fn_def(*e).ret;
                    self.canon(ret) == ty
                })
                .map(|&(.., e)| e)
                .collect()
        })
    }

    /// The code of each function that is the value of an arrow with a default of `defaults` or
    /// stands for one, with that one's place in it, in a fixed order. Which arrows are values
    /// somewhere is the program's to say.
    fn arrow_codes(&self, defaults: &[DefId]) -> Vec<(FuncId, usize)> {
        let o = super::record::never_kept("the arrows that are values");
        let all = self.hir.arrow_defaults().all(o);
        let place = |e: &DefId| all.iter().find(|a| a.2 == *e).map(|a| a.0);
        let arrows: Vec<Option<Span>> = defaults.iter().map(place).collect();
        let mut out = vec![];
        for (work, &fid) in &self.work_map {
            let Some((mut d, thunk)) = value_def(work) else {
                continue;
            };
            while let hir::Def::Fn(f) = self.hir.def(d) {
                // Without a thunk, only a closure with captures has its code as a value.
                if !thunk && f.captures.is_empty() {
                    break;
                }
                if let Some(k) = arrows.iter().position(|at| *at == Some(f.span)) {
                    out.push((fid, k));
                    break;
                }
                match self.hir.fn_shapes().get(&f.span).and_then(|s| s.wraps) {
                    Some(w) => d = w,
                    None => break,
                }
            }
        }
        out.sort_by_key(|e| e.0 .0);
        out
    }

    /// The code of each function that may be a value and takes another type than a function of the
    /// parameters `params` (never_seen.rs), in a fixed order. A class where another class is
    /// expected is no other type: a function that takes the base class is one that takes the
    /// subclass.
    pub(super) fn codes_taking_values(&mut self, params: &[TyId]) -> Vec<FuncId> {
        let values: Vec<(FuncId, DefId, Vec<TyId>, bool)> = (self.work_map.iter())
            .filter_map(|(work, &fid)| {
                let (d, thunk) = value_def(work)?;
                Some((fid, d, value_args(work).to_vec(), thunk))
            })
            .collect();
        let mut out = vec![];
        for (fid, d, targs, thunk) in values {
            let hir::Def::Fn(f) = self.hir.def(d) else {
                continue;
            };
            if !thunk && f.captures.is_empty() {
                continue;
            }
            let before = f.captures.len() + usize::from(f.self_ty.is_some());
            let own = &f.params[before.min(f.params.len())..];
            let tys: Vec<TyId> = own.iter().map(|p| p.ty).collect();
            let takes = (params.iter().zip(tys)).any(|(&p, t)| {
                let (t, p) = (self.subst(t, &targs), self.canon(p));
                self.canon(t) != p && !(self.is_class(t) && self.is_class(p))
            });
            if takes {
                out.push(fid);
            }
        }
        out.sort_by(|a, b| {
            let symbol = |f: &FuncId| self.funcs[f.0 as usize].as_ref().map(|f| f.symbol.as_str());
            (symbol(a), a.0).cmp(&(symbol(b), b.0))
        });
        out
    }

    /// The code of each function that may be a value and its `(name, length, kind)`, in a fixed
    /// order; the kind is what `console.log` writes (`KINDS`).
    fn fn_codes(&self) -> Vec<(FuncId, String, u32, u8)> {
        let mut out = vec![];
        for (work, &fid) in &self.work_map {
            let Some((d, thunk)) = value_def(work) else {
                continue;
            };
            let hir::Def::Fn(value) = self.hir.def(d) else {
                continue;
            };
            let mut f = value;
            // Without a thunk, only a closure with captures has its code as a value.
            if !thunk && f.captures.is_empty() {
                continue;
            }
            let mut shape = self.hir.fn_shapes().get(&f.span);
            // A wrapper's own name (`bound f`) goes before the wrapped function's.
            let mut name = shape.and_then(|s| s.name.as_deref());
            while let Some(w) = shape.and_then(|s| s.wraps) {
                let hir::Def::Fn(inner) = self.hir.def(w) else {
                    break;
                };
                f = inner;
                shape = self.hir.fn_shapes().get(&f.span);
                name = name.or(shape.and_then(|s| s.name.as_deref()));
            }
            let name = name.unwrap_or(hir::declared_fn_name(&f.name));
            let kind = u8::from(f.is_async) + 2 * u8::from(f.is_generator);
            out.push((fid, name.to_string(), shape.map_or(0, |s| s.length), kind));
        }
        // By symbol: which was requested first is no order of the program's.
        let symbol = |f: FuncId| self.funcs[f.0 as usize].as_ref().map(|f| f.symbol.as_str());
        out.sort_by(|a, b| (symbol(a.0), a.0).cmp(&(symbol(b.0), b.0)));
        out
    }
}

impl FnLower<'_, '_> {
    /// `f.length` (`Intrinsic::FnLength`).
    pub(super) fn fn_length(&mut self, f: &hir::Expr) -> Operand {
        let code = self.fn_code_of(f);
        self.fn_length_of(code)
    }

    /// `f.name` (`Intrinsic::FnName`).
    pub(super) fn fn_name(&mut self, f: &hir::Expr) -> Operand {
        let code = self.fn_code_of(f);
        self.fn_name_of(code)
    }

    /// The code of function value `f`, or of the function the wrappers around it stand for
    /// (closure/fn_wrappers.rs): in JavaScript a function converted to another function type is
    /// the same object, with its own `length` and `name`. A read of either keeps the wrappers'
    /// identity, as a comparison does.
    fn fn_code_of(&mut self, f: &hir::Expr) -> Operand {
        let fty = self.sub(f.ty);
        let fv = self.expr(f);
        let fp = self.place_of(fv, fty);
        self.cx.note_fn_identity();
        let fp = self.fn_root(&fp);
        Operand::Copy(proj(&fp, Proj::Field(0)))
    }

    pub(super) fn fn_length_of(&mut self, code: Operand) -> Operand {
        let glue = self.cx.fn_table(Glue::FnLength);
        let out = Place::local(self.temp(Ty::F64));
        self.call(Callee::Func(glue), vec![code], Some(out.clone()), false);
        Operand::Copy(out)
    }

    pub(super) fn fn_name_of(&mut self, code: Operand) -> Operand {
        let glue = self.cx.fn_table(Glue::FnName);
        let st = self.cx.str_ty();
        let vt = self.cx.ty(st);
        let out = Place::local(self.temp(vt));
        let at = self.addr(out.clone());
        self.call(Callee::Func(glue), vec![code, at], None, false);
        Operand::Copy(out)
    }

    /// A function value in the text of `console.log`, as Node writes it (`format.rs`).
    pub(super) fn format_fn(&mut self, buf: &Operand, place: &Place) {
        let code = Operand::Copy(proj(place, Proj::Field(0)));
        let kind = self.cx.fn_table(Glue::FnKind);
        let k = Place::local(self.temp(Ty::U8));
        self.call(
            Callee::Func(kind),
            vec![code.clone()],
            Some(k.clone()),
            false,
        );
        let join = self.new_block();
        for (i, word) in KINDS.iter().enumerate() {
            let is = Rvalue::Binary(BinOp::Eq, Operand::Copy(k.clone()), cint(i as i128, Ty::U8));
            let is = self.rvalue_temp(Ty::Bool, is);
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            self.push_text(buf, &format!("[{word}"));
            self.goto(join);
            self.switch_to(no);
        }
        self.goto(join);
        self.switch_to(join);
        let name = self.fn_name_of(code);
        let st = self.cx.str_ty();
        let vt = self.cx.ty(st);
        let name = Place::local(self.copy_to_temp(name, vt));
        // The word of a string's lengths: zero for an empty one.
        let lengths = Operand::Copy(proj(&name, Proj::Field(1)));
        let none = Rvalue::Binary(BinOp::Eq, lengths, cint(0, Ty::U64));
        let none = self.rvalue_temp(Ty::Bool, none);
        let (anonymous, named, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(none, anonymous, named);
        self.switch_to(anonymous);
        self.push_text(buf, " (anonymous)]");
        self.goto(done);
        self.switch_to(named);
        self.push_text(buf, ": ");
        let at = self.addr(name);
        self.push_str(buf, at);
        self.push_text(buf, "]");
        self.goto(done);
        self.switch_to(done);
    }

    /// The body of `Glue::FnKind`: the index in `KINDS` of the function with code `code`.
    pub(super) fn fn_kind_body(&mut self, code: vir::Local) {
        for (f, _, _, kind) in self.cx.fn_codes() {
            if kind != 0 {
                let next = self.on_code(code, f);
                self.terminate(Terminator::Return(cint(i128::from(kind), Ty::U8)));
                self.switch_to(next);
            }
        }
        self.terminate(Terminator::Return(cint(0, Ty::U8)));
    }

    /// `length` and `name` in the `AnyGet` slot body of a function type: answered here, and any
    /// other key goes on in the current block.
    pub(super) fn fn_own_get(&mut self, data: vir::Local, key: vir::Local, out: &Place, ty: TyId) {
        // A class object: one closure type for every class, whose code says nothing of the
        // class; its `name` is read from the text it prints, its `length` stops as before (#924).
        if let Some(tag) = self.cx.class_object_tag(ty) {
            return self.class_object_name(data, key, out, ty, tag);
        }
        let vp = self.any_value_place(data, ty);
        let next = self.on_key(key, "length");
        let n = self.fn_length_of(Operand::Copy(proj(&vp, Proj::Field(0))));
        let f64_ = self.cx.intern(TyKind::Float(FloatTy::F64));
        self.any_box_into(n, f64_, out);
        self.ret_status(ST_OK);
        self.switch_to(next);
        let next = self.on_key(key, "name");
        let s = self.fn_name_of(Operand::Copy(proj(&vp, Proj::Field(0))));
        let st = self.cx.str_ty();
        self.any_box_into(s, st, out);
        self.ret_status(ST_OK);
        self.switch_to(next);
    }

    /// `name` of the class object in `data` (of type `ty`, tag `tag`: `class_object_tag`), as
    /// Node gives it: `Number` for the `Number` kind's; otherwise the capture `name` of the
    /// closure the hook `classObject` (or `classObjectStatics`) made (std/lang/hooks/
    /// class_object.velt), which velt_sema gives each class's name.
    fn class_object_name(
        &mut self,
        data: vir::Local,
        key: vir::Local,
        out: &Place,
        ty: TyId,
        tag: TyId,
    ) {
        let maker = match self.cx.kind(tag) {
            TyKind::Float(_) => None,
            TyKind::Bool => Some(velt_common::std_hook!(class_object_statics)),
            _ => Some(velt_common::std_hook!(class_object)),
        };
        let field = match maker {
            Some(m) => match self.prelude_closure(m) {
                Some(d) => match self.capture_field(d, "name") {
                    Some(k) => Some((d, k)),
                    None => return,
                },
                None => return,
            },
            None => None,
        };
        let next = self.on_key(key, "name");
        let st = self.cx.str_ty();
        let name = match field {
            None => self.str_lit("Number"),
            Some((def, k)) => {
                let vp = self.any_value_place(data, ty);
                let ea = self.cx.env_agg(def, &[]);
                let env = proj(&vp, Proj::Field(1));
                let name = proj(&proj(&env, Proj::Deref(Ty::Agg(ea))), Proj::Field(k));
                Operand::Copy(name)
            }
        };
        self.any_box_into(name, st, out);
        self.ret_status(ST_OK);
        self.switch_to(next);
    }

    /// The field of closure `def`'s environment that holds its capture `name`.
    fn capture_field(&self, def: DefId, name: &str) -> Option<u32> {
        let f = self.cx.fn_def(def);
        let k = (f.captures.iter()).position(|c| f.body.locals[c.inner.0 as usize].name == name)?;
        Some(self.cx.env_header(def) + k as u32)
    }

    /// Has an arrow of the program a default for parameter `i` of type `ty` that a call through
    /// `any` fills in?
    pub(super) fn has_arrow_default(&mut self, i: u32, ty: TyId) -> bool {
        !self.cx.arrow_defaults(i, ty).is_empty()
    }

    /// The default of parameter `i`, of type `ty`, of the function with code `code`, called through
    /// `any` without it, into `slot`, and on to `done`; in the current block where it has none.
    pub(super) fn arrow_default_into(
        &mut self,
        code: Operand,
        (i, ty): (u32, TyId),
        slot: &Place,
        done: vir::BlockId,
    ) {
        let work = Work::Glue(Glue::ArrowDefault(i), ty);
        let glue = self.cx.func_direct(work, self.mode);
        let at = self.addr(slot.clone());
        let found = Place::local(self.temp(Ty::Bool));
        self.call(
            Callee::Func(glue),
            vec![code, at],
            Some(found.clone()),
            false,
        );
        let none = self.new_block();
        self.branch(Operand::Copy(found), done, none);
        self.switch_to(none);
    }

    /// The body of `Glue::ArrowDefault`: which of the defaults the arrow has is found by its code
    /// (`Glue::ArrowCode`), when every function that became a value has its own.
    pub(super) fn arrow_default_body(
        &mut self,
        code: vir::Local,
        out: vir::Local,
        i: u32,
        ty: TyId,
    ) {
        let vt = self.cx.ty(ty);
        let at = Place {
            local: out,
            proj: vec![Proj::Deref(vt)],
        };
        let table = self.cx.fn_table_of(Glue::ArrowCode(i), ty);
        let which = Place::local(self.temp(Ty::U32));
        self.call(
            Callee::Func(table),
            vec![Operand::Copy(Place::local(code))],
            Some(which.clone()),
            false,
        );
        let defaults = self.cx.arrow_defaults(i, ty);
        let cases: Vec<vir::BlockId> = defaults.iter().map(|_| self.new_block()).collect();
        let none = self.new_block();
        self.terminate(Terminator::Switch {
            value: Operand::Copy(which),
            cases: (cases.iter().enumerate())
                .map(|(k, b)| (k as i128 + 1, *b))
                .collect(),
            default: none,
        });
        for (b, e) in cases.into_iter().zip(defaults) {
            self.switch_to(b);
            // What it throws is reported as uncaught (sema has the arrow apply one that throws).
            self.push_scope(ScopeKind::Uncaught);
            let v = self.fn_props_scoped(|lw| lw.call_std_hook(e, vec![], vec![]));
            self.scopes.pop();
            self.store(at.clone(), v);
            self.terminate(Terminator::Return(Self::ctrue()));
        }
        self.switch_to(none);
        let none = Operand::Const(vir::Const::Bool(false), Ty::Bool);
        self.terminate(Terminator::Return(none));
    }

    /// The body of `Glue::ArrowCode`: the place in `Cx::arrow_defaults` of the default of the
    /// arrow with code `code`, from 1; 0 for any other function.
    pub(super) fn arrow_code_body(&mut self, code: vir::Local, i: u32, ty: TyId) {
        let arrows = self.cx.arrow_defaults(i, ty);
        let codes = self.cx.arrow_codes(&arrows);
        let slot = self.code_slot(code, codes.len());
        for (f, k) in codes {
            let next = self.on_code(code, f);
            self.return_code(code, k as u32 + 1, &slot);
            self.switch_to(next);
        }
        self.return_code(code, 0, &slot);
    }

    /// The block for code `code` equal to `f`'s (the current block when it is), the other
    /// returned.
    pub(super) fn on_code(&mut self, code: vir::Local, f: FuncId) -> vir::BlockId {
        let same = Rvalue::Binary(BinOp::Eq, Operand::Copy(Place::local(code)), cfunc(f));
        let same = self.rvalue_temp(Ty::Bool, same);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(same, yes, no);
        self.switch_to(yes);
        no
    }

    /// The body of `Glue::FnLength`.
    pub(super) fn fn_length_body(&mut self, code: vir::Local) {
        for (f, _, length, _) in self.cx.fn_codes() {
            if length != 0 {
                let next = self.on_code(code, f);
                let v = Operand::Const(vir::Const::Float(f64::from(length)), Ty::F64);
                self.terminate(Terminator::Return(v));
                self.switch_to(next);
            }
        }
        let v = Operand::Const(vir::Const::Float(0.0), Ty::F64);
        self.terminate(Terminator::Return(v));
    }

    /// The body of `Glue::FnName`.
    pub(super) fn fn_name_body(&mut self, code: vir::Local, out: vir::Local) {
        let st = self.cx.str_ty();
        let vt = self.cx.ty(st);
        let at = Place {
            local: out,
            proj: vec![Proj::Deref(vt)],
        };
        for (f, name, _, _) in self.cx.fn_codes() {
            if !name.is_empty() {
                let next = self.on_code(code, f);
                let s = self.str_lit(&name);
                self.store(at.clone(), s);
                self.terminate(Terminator::Return(super::unit()));
                self.switch_to(next);
            }
        }
        let s = self.str_lit("");
        self.store(at, s);
        self.terminate(Terminator::Return(super::unit()));
    }
}
