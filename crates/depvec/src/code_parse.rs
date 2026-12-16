//! Vector set `code-parse`: does a teaching example parse? The Python side
//! is the retired `scripts/check-card-code.py` check: `compile(code, id, "exec")` for
//! Python and esbuild's transform for JavaScript and TypeScript. Here
//! `ruff_python_parser` (target Python 3.12, the pinned version) and
//! `oxc_parser` with `oxc_semantic`'s syntax checks answer the same
//! question. The output is only "parsed" or an error.
//!
//! Known gap: `compile()` also runs scope checks (`return` outside a
//! function, a repeated argument name). `ruff_python_parser` leaves those
//! to ruff's own checker, so the vectors do not cover them
//! (`docs/rust-migration.md`, set `code-parse`).
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use ruff_python_ast::PythonVersion;
use ruff_python_parser::{parse_unchecked, Mode, ParseOptions};
use serde_json::{json, Value};

pub fn run(op: &str, input: &Value) -> Result<Value, String> {
    match op {
        "python-parse" => python(input.as_str().ok_or("input is not text")?),
        "js-parse" => {
            let loader = input["loader"].as_str().ok_or("no loader")?;
            let code = input["code"].as_str().ok_or("no code")?;
            javascript(loader, code)
        }
        _ => Err("unknown op".to_owned()),
    }
}

fn python(code: &str) -> Result<Value, String> {
    let options = ParseOptions::from(Mode::Module).with_target_version(PythonVersion::PY312);
    if parse_unchecked(code, options).has_no_syntax_errors() {
        Ok(json!("parsed"))
    } else {
        Err("does not parse".to_owned())
    }
}

fn javascript(loader: &str, code: &str) -> Result<Value, String> {
    // The loaders the retired `check-card-code.py` passed to esbuild, as ES modules.
    let source_type = match loader {
        "js" => SourceType::mjs(),
        "jsx" => SourceType::jsx(),
        "ts" => SourceType::ts(),
        "tsx" => SourceType::tsx(),
        _ => return Err("unknown loader".to_owned()),
    };
    parse_js(source_type, code)
}

fn parse_js(source_type: SourceType, code: &str) -> Result<Value, String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, code, source_type).parse();
    if parsed.fatal_error || parsed.diagnostics.has_errors() {
        return Err("does not parse".to_owned());
    }
    let checked = SemanticBuilder::new()
        .with_check_syntax_error(true)
        .build(&parsed.program);
    if !checked.diagnostics.has_errors() {
        Ok(json!("parsed"))
    } else {
        Err("does not parse".to_owned())
    }
}

// An example without imports or exports may be a script. As in esbuild,
// consecutive examples can redeclare a top-level function in that case.
pub fn card_js(loader: &str, code: &str) -> bool {
    let source_type = match loader {
        "js" => SourceType::mjs(),
        "jsx" => SourceType::jsx(),
        "ts" => SourceType::ts(),
        "tsx" => SourceType::tsx(),
        _ => return false,
    };
    parse_js(source_type.with_unambiguous(true), code).is_ok()
}

#[derive(Default)]
struct Scope {
    function: bool,
    in_loop: bool,
    invalid: bool,
}

use ruff_python_ast::{
    visitor::{self, Visitor},
    Mod, Parameters, Stmt,
};

impl<'a> Visitor<'a> for Scope {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        let old = (self.function, self.in_loop);
        match stmt {
            Stmt::FunctionDef(_) => {
                self.function = true;
                self.in_loop = false;
            }
            Stmt::ClassDef(_) => {
                self.function = false;
                self.in_loop = false;
            }
            Stmt::For(_) | Stmt::While(_) => self.in_loop = true,
            Stmt::Return(_) if !self.function => self.invalid = true,
            Stmt::Break(_) | Stmt::Continue(_) if !self.in_loop => self.invalid = true,
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
        (self.function, self.in_loop) = old;
    }
    fn visit_parameters(&mut self, params: &'a Parameters) {
        let mut seen = std::collections::HashSet::new();
        self.invalid |= params.iter().any(|p| !seen.insert(p.name().as_str()));
        visitor::walk_parameters(self, params);
    }
}

pub fn card_python(code: &str) -> bool {
    let options = ParseOptions::from(Mode::Module).with_target_version(PythonVersion::PY312);
    let parsed = parse_unchecked(code, options);
    let Mod::Module(module) = parsed.syntax() else {
        return false;
    };
    let mut scope = Scope::default();
    scope.visit_body(&module.body);
    parsed.has_no_syntax_errors() && !scope.invalid
}

#[test]
fn card_scope_checks_allow_script_redeclarations_but_reject_invalid_examples() {
    assert!(card_js(
        "jsx",
        "function Profile() {} function Profile() { return <p/>; }"
    ));
    assert!(!card_js("js", "const a = 1; const a = 2;"));
    assert!(card_python("def f(a): return a"));
    for code in [
        "return 1",
        "break",
        "def f(x,x): pass",
        "class C:\n    return 1",
    ] {
        assert!(!card_python(code))
    }
}
