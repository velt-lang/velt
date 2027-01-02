//! Node's `process` members that cost nothing at run time, on the builtin `process` namespace:
//! `process.stdout.write(s)` and `process.stderr.write(s)` (a string, without a newline; `true`
//! like Node), and `process.env.NAME` / `process.env[name]` (`string | null`: there is no
//! `undefined`), `process.argv` (Node's layout) and `process.pid`. They are calls of the prelude's
//! `processWrite` / `processEnv` / `processArgv`
//! (std/prelude/process.velt). `process.exit` is an intrinsic (`builtins`); the rest of Node's
//! `process` lives in `velt/process`.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, TyId};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// An expression the source doesn't contain (an argument filled in for the prelude call).
fn synthetic(kind: ast::ExprKind, span: Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    }
}

/// The stream number std's `writeStr` takes for `process.<name>`.
fn stream_of(name: &str) -> Option<i64> {
    match name {
        "stdout" => Some(1),
        "stderr" => Some(2),
        _ => None,
    }
}

impl FnCx<'_, '_> {
    /// Is `e` the builtin `process` (not a local or an item of that name)?
    fn is_builtin_process(&mut self, e: &ast::Expr) -> bool {
        let ast::ExprKind::Ident(id) = &e.kind else {
            return false;
        };
        crate::global_this::global_spelling(&id.name) == "process"
            && !self.is_local_name(&id.name)
            && self.lookup_item(&id.name, id.span).is_none()
    }

    /// `process.<member>` where `object` is that member access: the member's name.
    fn process_member<'e>(&mut self, object: &'e ast::Expr) -> Option<&'e ast::Ident> {
        let ast::ExprKind::Member {
            object: base,
            prop,
            optional: false,
        } = &object.kind
        else {
            return None;
        };
        self.is_builtin_process(base).then_some(prop)
    }

    /// `process.stdout.write(s)` / `process.stderr.write(s)`; `None` for anything else.
    pub(super) fn process_write_call(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let stream = self.process_member(object)?;
        let fd = stream_of(&stream.name)?;
        if prop.name != "write" {
            let msg = format!("`process.{}` has no method `{}`", stream.name, prop.name);
            self.cx.error(
                velt_common::Diagnostic::error(msg, prop.span)
                    .with_note("use `write(s)`, or `velt/process` for byte writes"),
            );
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        }
        let fd = synthetic(
            ast::ExprKind::Lit(ast::Lit::Int {
                value: velt_common::U128::new(fd as u128),
                suffix: None,
            }),
            stream.span,
        );
        let mut full = vec![fd];
        full.extend(args.iter().cloned());
        let what = format!("process.{}.write", stream.name);
        Some(self.prelude_call(
            velt_common::std_hook!(process_write),
            &what,
            &[],
            &full,
            exp,
            span,
        ))
    }

    /// `process.env.NAME`; `None` for anything else.
    pub(super) fn process_env_member(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        if self.process_member(object)?.name != "env" {
            return None;
        }
        let name = synthetic(
            ast::ExprKind::Lit(ast::Lit::Str(prop.name.clone())),
            prop.span,
        );
        let call = hooks::process_env(ty::Str::of(name));
        Some(call.check_as(self, "process.env", exp, span))
    }

    /// `process.argv`: Node's `[runtime, script, ...args]`, a fresh array per read; `None` for
    /// anything else.
    pub(super) fn process_argv_member(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        if prop.name != "argv" || !self.is_builtin_process(object) {
            return None;
        }
        Some(hooks::process_argv().check_as(self, "process.argv", exp, span))
    }

    /// `process.pid`: this process's id, a number as in Node; `None` for anything else.
    pub(super) fn process_pid_member(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        if prop.name != "pid" || !self.is_builtin_process(object) {
            return None;
        }
        Some(hooks::process_pid().check_as(self, "process.pid", exp, span))
    }

    /// Is `e` the builtin `process.argv`?
    fn is_process_argv(&mut self, e: &ast::Expr) -> bool {
        self.process_member(e).is_some_and(|m| m.name == "argv")
    }

    fn argv_mutation(&mut self, span: Span) {
        self.cx.error(
            velt_common::Diagnostic::error(
                "`process.argv` can't be changed in place: each read is a new array",
                span,
            )
            .with_note(
                "TypeScript allows this (Node keeps one array, so changes persist), but in Velt \
                 the change would be lost; copy it first: `const argv = process.argv`, then \
                 change `argv`",
            ),
        );
    }

    /// `process.argv.push(x)` and other in-place array methods (reported; returns whether).
    pub(super) fn reject_argv_mutation_call(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
    ) -> bool {
        const MUTATING: &[&str] = &[
            "push",
            "pop",
            "shift",
            "unshift",
            "splice",
            "sort",
            "reverse",
            "fill",
            "copyWithin",
            "truncate",
        ];
        if !MUTATING.contains(&prop.name.as_str()) || !self.is_process_argv(object) {
            return false;
        }
        self.argv_mutation(prop.span);
        true
    }

    /// `process.argv = …` / `process.argv[i] = …` (reported; returns whether).
    pub(super) fn reject_argv_assign(&mut self, target: &ast::Expr) -> bool {
        let base = match &target.kind {
            ast::ExprKind::Index { object, .. } => object.as_ref(),
            _ => target,
        };
        if !self.is_process_argv(base) {
            return false;
        }
        self.argv_mutation(target.span);
        true
    }

    /// Is `target` `process.env.NAME` or `process.env[name]`?
    fn is_env_entry(&mut self, target: &ast::Expr) -> bool {
        let (ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. }) =
            &target.kind
        else {
            return false;
        };
        self.process_member(object).is_some_and(|m| m.name == "env")
    }

    /// `process.env.NAME = v` / `process.env[name] = v` (reported): environment variables are
    /// set with `setEnv` of `velt/process`.
    pub(super) fn reject_env_assign(&mut self, target: &ast::Expr) -> bool {
        if !self.is_env_entry(target) {
            return false;
        }
        self.cx.error(
            velt_common::Diagnostic::error("cannot assign to `process.env`", target.span)
                .with_note(
                    "use `setEnv(name, value)` from `velt/process` (not synchronized with reads \
                     on other threads: set variables at startup)",
                ),
        );
        true
    }

    /// `delete process.env.NAME` / `delete process.env[name]` (reported): environment variables
    /// are removed with `removeEnv` of `velt/process`.
    pub(super) fn reject_env_delete(&mut self, target: &ast::Expr) -> bool {
        if !self.is_env_entry(target) {
            return false;
        }
        self.cx.error(
            velt_common::Diagnostic::error("cannot `delete` from `process.env`", target.span)
                .with_note("use `removeEnv(name)` from `velt/process`"),
        );
        true
    }

    /// `process.env[name]`; `None` for anything else.
    pub(super) fn process_env_index(
        &mut self,
        object: &ast::Expr,
        index: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        if self.process_member(object)?.name != "env" {
            return None;
        }
        let call = hooks::process_env(ty::Str::of(index.clone()));
        Some(call.check_as(self, "process.env", None, span))
    }
}

/// Where Node's `process.<name>` lives in Velt, for a `name` that is not a value of the builtin
/// `process`. That namespace has `exit`, `memoryUsage()`, `stdout.write`, `stderr.write` and
/// `env` (`super::process`); the rest is in `velt/process`.
pub(super) fn process_note(name: &str) -> String {
    match name {
        "stdout" | "stderr" => format!(
            "call `process.{name}.write(s)`; for bytes, `import {{ stdout }} from \"velt/process\"`"
        ),
        "env" => "read a variable with `process.env.NAME` or `process.env[name]` \
                  (`string | null`); set one with `setEnv(name, value)` of `velt/process`; list \
                  them all with `envAll()` of `velt/process` (a `Record<string, string>`)"
            .to_string(),
        "cwd" | "chdir" => {
            format!("use `import {{ {name} }} from \"velt/process\"`: `{name}` is a function there")
        }
        _ => "the builtin `process` has `process.env.NAME`, `process.stdout.write(s)`, \
              `process.argv`, `process.pid`, `process.exit(code)` and `process.memoryUsage()`; \
              `cwd()` is in \
              `velt/process`"
            .to_string(),
    }
}
