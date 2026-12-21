//! Static file and import references. No script or test is evaluated.
use careerbrew_xtask::python_source;
use ruff_python_ast::{
    visitor::{self, Visitor},
    Expr, Operator, Stmt,
};
use ruff_text_size::{Ranged, TextRange};
use std::{collections::BTreeSet, io};

fn joined(expr: &Expr) -> Option<String> {
    match expr {
        Expr::StringLiteral(lit) => Some(lit.value.to_string()),
        Expr::BinOp(b) if b.op == Operator::Div => {
            let right = joined(&b.right)?;
            match b.left.as_ref() {
                Expr::Name(_) | Expr::Attribute(_) => Some(right),
                left => Some(format!("{}/{right}", joined(left)?)),
            }
        }
        Expr::Call(c)
            if c.arguments.keywords.is_empty()
                && matches!(c.func.as_ref(),Expr::Name(n) if matches!(n.id.as_str(),"Path"|"PurePath"|"PurePosixPath")) =>
        {
            Some(
                c.arguments
                    .args
                    .iter()
                    .map(joined)
                    .collect::<Option<Vec<_>>>()?
                    .join("/"),
            )
        }
        _ => None,
    }
}

#[derive(Default)]
pub struct References {
    literals: BTreeSet<String>,
    imports: BTreeSet<String>,
    patterns: Vec<Vec<Option<glob::Pattern>>>,
    glob_args: std::collections::HashSet<TextRange>,
}

impl<'a> Visitor<'a> for References {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::Import(i) => self
                .imports
                .extend(i.names.iter().map(|name| name.name.to_string())),
            Stmt::ImportFrom(i) if i.level == 0 => {
                if let Some(module) = &i.module {
                    self.imports.insert(module.to_string());
                    self.imports.extend(
                        i.names
                            .iter()
                            .map(|alias| format!("{module}.{}", alias.name)),
                    );
                }
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Call(call) = expr {
            if let (Expr::Attribute(attr), Some(Expr::StringLiteral(arg))) =
                (call.func.as_ref(), call.arguments.args.first())
            {
                if matches!(attr.attr.as_str(), "glob" | "rglob" | "iglob") {
                    self.glob_args.insert(arg.range());
                    let mut parts = match attr.value.as_ref() {
                        Expr::Name(n) if matches!(n.id.as_str(), "ROOT" | "glob") => Vec::new(),
                        e => vec![joined(e).unwrap_or_else(|| "**".to_owned())],
                    };
                    if attr.attr.as_str() == "rglob" {
                        parts.push("**".into());
                    }
                    parts.push(arg.value.to_string());
                    self.literal(&parts.join("/"));
                }
            }
        }
        if !self.glob_args.contains(&expr.range()) {
            if let Some(value) = joined(expr) {
                self.literal(&value);
            }
        }
        visitor::walk_expr(self, expr);
    }
}

impl References {
    fn literal(&mut self, raw: &str) {
        let path = raw.strip_prefix("./").unwrap_or(raw).trim_end_matches('/');
        self.literals.insert(path.to_owned());
    }

    pub fn parse(path: &str, source: &str) -> io::Result<Self> {
        let mut result = Self::default();
        if path.ends_with(".sh") {
            for token in shell_tokens(source)? {
                let rooted = ["./", "$ROOT/", "${ROOT}/"]
                    .iter()
                    .find_map(|p| token.strip_prefix(p));
                let name = rooted.unwrap_or(&token);
                if !name.is_empty()
                    && (rooted.is_some() || name.contains('/'))
                    && !name.contains(['$', '`'])
                {
                    result
                        .literals
                        .insert(name.trim_end_matches('/').to_owned());
                }
            }
        } else {
            python_source::visit(source, &mut result)?;
        }
        for literal in &result.literals {
            if !literal.contains(['*', '?', '[']) {
                continue;
            }
            let parts = literal.split('/').map(|segment| {
                if segment == "**" {
                    return Ok(None);
                }
                // A repeated star within one segment is still a single wildcard.
                let mut segment = segment.to_string();
                while segment.contains("**") {
                    segment = segment.replace("**", "*");
                }
                glob::Pattern::new(&segment)
                    .or_else(|_| glob::Pattern::new(&segment.replace('[', "[[]")))
                    .map(Some)
                    .map_err(|_| io::Error::other("invalid glob"))
            });
            result.patterns.push(parts.collect::<io::Result<_>>()?);
        }
        Ok(result)
    }

    fn matches(&self, path: &str) -> bool {
        if self.literals.contains(path) {
            return true;
        }
        let parts: Vec<_> = path.split('/').collect();
        self.patterns.iter().any(|pattern| {
            let mut positions = BTreeSet::from([0]);
            for segment in pattern {
                positions = match segment {
                    None => (*positions.first().unwrap()..=parts.len()).collect(),
                    Some(p) => positions
                        .into_iter()
                        .filter(|&i| i < parts.len() && p.matches(parts[i]))
                        .map(|i| i + 1)
                        .collect(),
                };
                if positions.is_empty() {
                    return false;
                }
            }
            positions.contains(&parts.len())
        })
    }

    pub fn mentions(&self, path: &str) -> bool {
        if let Some(script) = path
            .strip_prefix("scripts/")
            .and_then(|p| p.strip_suffix(".py"))
        {
            let module = script.replace('/', ".");
            if self.imports.contains(&module) || self.imports.contains(&format!("scripts.{module}"))
            {
                return true;
            }
        }
        if let Some((name, _)) = path
            .strip_prefix("skills/")
            .and_then(|rest| rest.split_once('/'))
        {
            if self.matches(&format!("skills/{name}")) {
                return true;
            }
        }
        self.matches(path)
    }
}

// Match shlex's whitespace splitting with punctuation, quotes and comments.
// Only path tokens matter. Operators and comment text cannot be dependencies.
fn shell_tokens(source: &str) -> io::Result<Vec<String>> {
    let invalid = || io::Error::other("unterminated shell word");
    let mut chars = source.chars();
    let mut quote = None;
    let mut tokens = Vec::new();
    let mut word = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if quote != Some('\'') => {
                let next = chars.next().ok_or_else(invalid)?;
                if quote == Some('"') && !matches!(next, '"' | '\\') {
                    word.push('\\');
                }
                word.push(next);
            }
            c if quote == Some(c) => quote = None,
            c if quote.is_some() => word.push(c),
            '\'' | '"' => quote = Some(ch),
            ' ' | '\t' | '\r' | '\n' | '(' | ')' | ';' | '<' | '>' | '|' | '&' | '#' => {
                if ch == '#' {
                    chars.by_ref().take_while(|&c| c != '\n').for_each(drop);
                }
                if !word.is_empty() {
                    tokens.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if quote.is_some() {
        return Err(invalid());
    }
    if !word.is_empty() {
        tokens.push(word);
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_paths_and_recursive_globs() {
        let references = References::parse(
            "example.py",
            r#"
import tasks.reader as reader
from scripts import report
from . import relative
doc = PurePosixPath("docs", "one.md")
pattern = (ROOT / "a").rglob("[ab]?/*.txt")
"#,
        )
        .unwrap();
        for path in [
            "scripts/tasks/reader.py",
            "scripts/report.py",
            "docs/one.md",
            "a/b1/data.txt",
            "a/x/y/a2/example.txt",
        ] {
            assert!(references.mentions(path), "{path}");
        }
        for path in [
            "scripts/relative.py",
            "a/c1/data.txt",
            "a/b1/extra/data.txt",
            "b2/file.txt",
        ] {
            assert!(!references.mentions(path), "{path}");
        }
    }

    #[test]
    fn quoted_shell_paths_operators_and_comments() {
        let refs = References::parse(
            "reader.sh",
            r#"cat<"${ROOT}/a b.tsv"|cat ./ROOT.md;cat "$ROOT/config/file" # no/read
cat ./a\ b.sh && echo "$unknown/skip.md""#,
        )
        .unwrap();
        for path in ["a b.tsv", "ROOT.md", "config/file", "a b.sh"] {
            assert!(refs.mentions(path), "{path}");
        }
        assert!(!refs.mentions("no/read"));
        assert!(References::parse("reader.sh", "echo 'broken").is_err());
    }
}
