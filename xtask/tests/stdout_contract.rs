//! Keep the output inventory tied to Clap and prevent unchecked CLI stdout writes.
use anyhow::{Context, Result, ensure};
use clap::{Command, CommandFactory};
use std::{fs, path::Path};
use syn::{
    Expr, Stmt,
    spanned::Spanned,
    visit::{self, Visit},
};
use tokmd::cli::Cli;
use walkdir::WalkDir;

#[test]
fn stdout_inventory_covers_clap_commands_and_formats() -> Result<()> {
    fn check(command: &Command, path: &str) -> Result<()> {
        if command.has_subcommands() {
            for child in command.get_subcommands() {
                let name = format!("{path} {}", child.get_name());
                check(child, name.trim_start())?;
            }
            return Ok(());
        }

        let key = format!("| `{path}` |");
        let mut rows = include_str!("../../docs/stdout.md")
            .lines()
            .filter_map(|line| line.strip_prefix(&key));
        let row = rows
            .next()
            .with_context(|| format!("missing stdout contract for {path}"))?;
        ensure!(
            rows.next().is_none(),
            "duplicate stdout contract for {path}"
        );
        let formats = row.split('|').next().context("missing format column")?;
        for arg in command.get_arguments().filter(|arg| {
            matches!(arg.get_long(), Some("format" | "mode")) || arg.get_id() == "shell"
        }) {
            for value in arg.get_possible_values() {
                let name = value.get_name();
                ensure!(
                    formats
                        .split(|c: char| !c.is_alphanumeric() && c != '-')
                        .any(|token| token == name),
                    "missing stdout contract for {path} {name}"
                );
            }
        }
        Ok(())
    }

    check(&Cli::command(), "")
}

// syn keeps literals, comments, and calls to eprintln! out of the macro check.
// Restrict direct stdout acquisition to existing reviewed owners. A handler
// using the shared helpers needn't be added to this list.
const STDOUT_OWNERS: &[&str] = &[
    "tokmd/src/stdout.rs",
    "tokmd/src/lib.rs",
    "tokmd/src/commands/check_ignore.rs",
    "tokmd/src/commands/gate/render.rs",
    "tokmd/src/commands/tools.rs",
    "tokmd-format/src/summary.rs",
    "tokmd-format/src/export.rs",
    "tokmd-scan/src/tokeignore/mod.rs",
];

fn named(path: &syn::Path, names: &[&str]) -> bool {
    path.segments
        .last()
        .is_some_and(|s| names.iter().any(|name| s.ident == *name))
}

fn ignored_macro(mac: &syn::Macro, path: &str) -> bool {
    if !named(&mac.path, &["write", "writeln"]) {
        return false;
    }
    let arguments = syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated;
    let Ok(arguments) = mac.parse_body_with(arguments) else {
        return true;
    };
    match arguments.first() {
        // The sensor Markdown renderer writes to a String through std::fmt::Write.
        Some(Expr::Path(p)) if path == "tokmd/src/commands/sensor/output.rs" => {
            !p.path.is_ident("s")
        }
        // Best-effort stderr guidance is independent of stdout success.
        Some(Expr::MethodCall(call)) if call.method == "lock" => !is_call(&call.receiver, "stderr"),
        _ => true,
    }
}

fn is_call(expr: &Expr, name: &str) -> bool {
    matches!(expr, Expr::Call(c) if matches!(&*c.func, Expr::Path(f) if named(&f.path, &[name])))
}

fn ignored_write(expr: &Expr, path: &str) -> bool {
    match expr {
        Expr::Macro(m) => ignored_macro(&m.mac, path),
        Expr::Paren(p) => ignored_write(&p.expr, path),
        Expr::MethodCall(call) => {
            matches!(
                call.method.to_string().as_str(),
                "write" | "write_all" | "write_fmt" | "write_vectored" | "flush"
            ) || ignored_write(&call.receiver, path)
        }
        Expr::Call(call) => {
            let Expr::Path(f) = &*call.func else {
                return false;
            };
            named(
                &f.path,
                &[
                    "write",
                    "write_all",
                    "write_fmt",
                    "write_vectored",
                    "flush",
                    "stream",
                    "line",
                    "write_to",
                    "write_output",
                    "write_report",
                    "write_json_output",
                    "write_analysis_stdout",
                ],
            ) || (named(&f.path, &["drop"]) && call.args.iter().any(|e| ignored_write(e, path)))
        }
        Expr::Assign(a) => matches!(*a.left, Expr::Infer(_)) && ignored_write(&a.right, path),
        _ => false,
    }
}

struct Check<'a> {
    path: &'a str,
    violations: Vec<String>,
}

impl Check<'_> {
    fn record(&mut self, node: &impl Spanned, reason: &str) {
        self.violations.push(format!(
            "{}:{} {reason}",
            self.path,
            node.span().start().line
        ));
    }
}

impl<'ast> Visit<'ast> for Check<'_> {
    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        // Test-only modules write fixtures with assertions. Production
        // modules of the same name are checked even behind feature flags.
        if module.attrs.iter().any(|attr| {
            attr.path().is_ident("cfg")
                && attr
                    .parse_args::<syn::Ident>()
                    .is_ok_and(|name| name == "test")
        }) {
            return;
        }
        visit::visit_item_mod(self, module);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if named(&mac.path, &["print", "println"]) {
            self.record(mac, "panicking stdout macro");
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method == "is_terminal" && is_call(&call.receiver, "stdout") {
            return;
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(f) = &*call.func
            && named(&f.path, &["stdout"])
            && !STDOUT_OWNERS.contains(&self.path)
        {
            self.record(call, "new raw stdout owner");
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        let ignored = match stmt {
            Stmt::Local(local) if matches!(local.pat, syn::Pat::Wild(_)) => local
                .init
                .as_ref()
                .is_some_and(|i| ignored_write(&i.expr, self.path)),
            Stmt::Expr(expr, Some(_)) => ignored_write(expr, self.path),
            Stmt::Macro(m) if m.semi_token.is_some() => ignored_macro(&m.mac, self.path),
            _ => false,
        };
        if ignored {
            self.record(stmt, "discarded write or flush result");
        }
        visit::visit_stmt(self, stmt);
    }
}

fn violations(path: &str, source: &str) -> Result<Vec<String>> {
    let file = syn::parse_file(source).with_context(|| format!("parse {path}"))?;
    let mut check = Check {
        path,
        violations: Vec::new(),
    };
    check.visit_file(&file);
    Ok(check.violations)
}

#[test]
fn cli_stdout_is_fallible() -> Result<()> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates");
    let mut failures = Vec::new();
    for root in [
        "tokmd/src",
        "tokmd-format/src/summary.rs",
        "tokmd-format/src/export.rs",
        "tokmd-scan/src/tokeignore/mod.rs",
    ] {
        for entry in WalkDir::new(crates.join(root)) {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "rs") {
                let name = path
                    .strip_prefix(&crates)?
                    .to_string_lossy()
                    .replace('\\', "/");
                failures.extend(violations(&name, &fs::read_to_string(path)?)?);
            }
        }
    }
    ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

#[test]
fn source_guard_detects_unchecked_output() -> Result<()> {
    for stmt in [
        "std::println!();",
        "print!(\"x\");",
        "let _ = writeln!(out);",
        "let _ = out.write_all(bytes);",
        "drop(out.flush());",
        "out.flush().ok();",
        "let _ = crate::stdout::line(name, value);",
        "let _ = crate::stdout::stream(name, render);",
        "_ = crate::stdout::write(name, bytes);",
        "let out = std::io::stdout();",
    ] {
        ensure!(
            !violations("new.rs", &format!("fn f() {{ {stmt} }}"))?.is_empty(),
            "missed {stmt}"
        );
    }
    let valid = r#"
        #[cfg(test)] mod tests { fn setup() { fs::write(path, bytes).unwrap(); } }
        fn f() {
            eprintln!("print!");
            writeln!(std::io::stderr().lock(), "warning").unwrap_or_default();
            writeln!(out)?;
            out.flush()?;
            std::io::stdout().is_terminal();
        }
    "#;
    ensure!(
        violations("new.rs", valid)?.is_empty(),
        "checked output rejected"
    );
    Ok(())
}
