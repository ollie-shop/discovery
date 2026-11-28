//! Read-only SQL guard for agent-supplied SQL.
//!
//! [`check_query`] accepts a single `SELECT` / `WITH` / `DESCRIBE` / `SHOW` / `SUMMARIZE` /
//! `PRAGMA table_info` statement. [`check_expr`] validates a SQL fragment (predicate or
//! expression) that the harness embeds in its own queries. Both reject DDL/DML keywords,
//! multiple statements, and anything that reads the local filesystem (`read_csv(…)`,
//! `glob(…)`, `FROM 'file.csv'` replacement scans, `getenv(…)`).

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("query rejected: {0}")]
pub struct GuardError(pub String);

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Str,
    Quoted(String),
    Sym(char),
    Num,
}

const ALLOWED_FIRST: &[&str] = &[
    "select",
    "with",
    "describe",
    "show",
    "summarize",
    "pragma",
    "from",
];

const DENIED_KEYWORDS: &[&str] = &[
    "insert",
    "update",
    "delete",
    "merge",
    "create",
    "drop",
    "alter",
    "attach",
    "detach",
    "copy",
    "export",
    "import",
    "install",
    "load",
    "set",
    "reset",
    "call",
    "checkpoint",
    "vacuum",
    "truncate",
    "grant",
    "revoke",
    "begin",
    "commit",
    "rollback",
    "use",
    "pragma",
    "prepare",
    "execute",
    "deallocate",
    "force",
];

const DENIED_FUNCTIONS: &[&str] = &[
    "glob",
    "sniff_csv",
    "getenv",
    "query",
    "query_table",
    "duckdb_secrets",
    "which_secret",
    "parquet_metadata",
    "parquet_schema",
    "parquet_file_metadata",
    "parquet_kv_metadata",
    "st_read",
    "load_extension",
];

const FROM_CLAUSE_END: &[&str] = &[
    "where",
    "group",
    "order",
    "having",
    "limit",
    "qualify",
    "window",
    "union",
    "except",
    "intersect",
    "select",
    "on",
    "using",
    "offset",
    "returning",
    "values",
];

fn tokenize(sql: &str) -> Result<Vec<Tok>, GuardError> {
    let chars: Vec<char> = sql.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '-' && chars.get(i + 1) == Some(&'-') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            if i >= chars.len() {
                return Err(GuardError("unterminated comment".into()));
            }
            i += 2;
        } else if c == '\'' {
            i += 1;
            loop {
                if i >= chars.len() {
                    return Err(GuardError("unterminated string literal".into()));
                }
                if chars[i] == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            out.push(Tok::Str);
        } else if c == '"' {
            let mut s = String::new();
            i += 1;
            loop {
                if i >= chars.len() {
                    return Err(GuardError("unterminated quoted identifier".into()));
                }
                if chars[i] == '"' {
                    if chars.get(i + 1) == Some(&'"') {
                        s.push('"');
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                s.push(chars[i]);
                i += 1;
            }
            out.push(Tok::Quoted(s));
        } else if c.is_ascii_alphabetic() || c == '_' {
            let mut s = String::new();
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '$')
            {
                s.push(chars[i].to_ascii_lowercase());
                i += 1;
            }
            out.push(Tok::Ident(s));
        } else if c.is_ascii_digit() {
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '.') {
                i += 1;
            }
            out.push(Tok::Num);
        } else if c == '$'
            && chars
                .get(i + 1)
                .is_some_and(|n| *n == '$' || n.is_ascii_alphabetic())
        {
            return Err(GuardError("dollar-quoted strings are not allowed".into()));
        } else {
            out.push(Tok::Sym(c));
            i += 1;
        }
    }
    Ok(out)
}

fn scan(toks: &[Tok], allow_leading_pragma: bool) -> Result<(), GuardError> {
    let mut depth: i32 = 0;
    let mut in_from: Vec<bool> = vec![false];
    for (idx, t) in toks.iter().enumerate() {
        let prev = if idx > 0 { toks.get(idx - 1) } else { None };
        let next = toks.get(idx + 1);
        match t {
            Tok::Sym('(') => {
                depth += 1;
                in_from.push(false);
            }
            Tok::Sym(')') => {
                depth -= 1;
                if depth < 0 {
                    return Err(GuardError("unbalanced parentheses".into()));
                }
                in_from.pop();
            }
            Tok::Sym(';') if toks[idx + 1..].iter().any(|t| *t != Tok::Sym(';')) => {
                return Err(GuardError("only one statement is allowed".into()));
            }
            Tok::Ident(w) => {
                let w = w.as_str();
                if DENIED_KEYWORDS.contains(&w)
                    && !(allow_leading_pragma && idx == 0 && w == "pragma")
                {
                    // allow keywords used as struct fields / qualified names: `x.update`
                    if !matches!(prev, Some(Tok::Sym('.'))) {
                        return Err(GuardError(format!(
                            "`{}` is not allowed (read-only)",
                            w.to_uppercase()
                        )));
                    }
                }
                let is_call = matches!(next, Some(Tok::Sym('(')));
                if is_call
                    && (DENIED_FUNCTIONS.contains(&w)
                        || w.starts_with("read_")
                        || w.ends_with("_scan")
                        || w.starts_with("parquet_"))
                {
                    return Err(GuardError(format!(
                        "function `{w}` reads external files and is not allowed"
                    )));
                }
                if w == "from" || w == "join" {
                    if let Some(top) = in_from.last_mut() {
                        *top = true;
                    }
                } else if FROM_CLAUSE_END.contains(&w)
                    && let Some(top) = in_from.last_mut()
                {
                    *top = false;
                }
            }
            Tok::Str | Tok::Quoted(_) => {
                let in_from_clause = *in_from.last().unwrap_or(&false);
                let after_from = matches!(prev, Some(Tok::Ident(p)) if p == "from" || p == "join")
                    || (in_from_clause && matches!(prev, Some(Tok::Sym(','))));
                if after_from {
                    let fileish = match t {
                        Tok::Str => true,
                        Tok::Quoted(s) => s.contains('.') || s.contains('/') || s.contains('\\'),
                        _ => false,
                    };
                    if fileish {
                        return Err(GuardError(
                            "reading files by path is not allowed; query canonical tables".into(),
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err(GuardError("unbalanced parentheses".into()));
    }
    Ok(())
}

/// The kind of read-only statement accepted by [`check_query`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatementKind {
    /// `SELECT` / `WITH` / `FROM …` — can be wrapped with a `LIMIT`.
    Select,
    /// `DESCRIBE` / `SHOW` / `SUMMARIZE` / `PRAGMA table_info`.
    Meta,
}

/// Validate a full read-only statement. Returns its kind and the SQL without trailing `;`.
pub fn check_query(sql: &str) -> Result<(StatementKind, String), GuardError> {
    let toks = tokenize(sql)?;
    let first = toks.iter().find(|t| **t != Tok::Sym('('));
    let first = match first {
        Some(Tok::Ident(w)) => w.clone(),
        Some(_) => {
            return Err(GuardError(
                "statement must start with SELECT/WITH/DESCRIBE/SHOW/SUMMARIZE".into(),
            ));
        }
        None => return Err(GuardError("empty query".into())),
    };
    if !ALLOWED_FIRST.contains(&first.as_str()) {
        return Err(GuardError(format!(
            "only SELECT, WITH, DESCRIBE, SHOW, SUMMARIZE and PRAGMA table_info are allowed (got {})",
            first.to_uppercase()
        )));
    }
    if first == "pragma" {
        match toks.get(1) {
            Some(Tok::Ident(w)) if w == "table_info" => {}
            _ => return Err(GuardError("only PRAGMA table_info is allowed".into())),
        }
    }
    scan(&toks, first == "pragma")?;
    let trimmed = sql
        .trim()
        .trim_end_matches(|c: char| c == ';' || c.is_whitespace())
        .to_string();
    let kind = match first.as_str() {
        "select" | "with" | "from" => StatementKind::Select,
        _ => StatementKind::Meta,
    };
    Ok((kind, trimmed))
}

/// Validate a SQL fragment (a predicate or expression over `session_features`) that will be
/// embedded in a harness query.
pub fn check_expr(expr: &str) -> Result<(), GuardError> {
    if expr.trim().is_empty() {
        return Err(GuardError("empty expression".into()));
    }
    let toks = tokenize(expr)?;
    if toks.contains(&Tok::Sym(';')) {
        return Err(GuardError("`;` is not allowed in an expression".into()));
    }
    scan(&toks, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_read_only() {
        for q in [
            "SELECT 1",
            "select * from sessions where device = 'mobile';",
            "WITH a AS (SELECT * FROM events) SELECT count(*) FROM a",
            "DESCRIBE sessions",
            "SHOW TABLES",
            "SUMMARIZE sessions",
            "PRAGMA table_info('sessions')",
            "-- comment\nSELECT 'drop table x' AS s",
            "SELECT replace(name, 'a', 'b') FROM events",
            "(SELECT 1) UNION ALL (SELECT 2)",
            "SELECT * FROM sessions s JOIN events e ON s.session_id = e.session_id WHERE e.name IN ('a', 'b')",
        ] {
            assert!(check_query(q).is_ok(), "{q}: {:?}", check_query(q));
        }
    }

    #[test]
    fn rejects_writes_and_files() {
        for q in [
            "DELETE FROM sessions",
            "DROP TABLE sessions",
            "CREATE TABLE x AS SELECT 1",
            "INSERT INTO sessions VALUES (1)",
            "SELECT 1; DROP TABLE sessions",
            "UPDATE sessions SET device = 'x'",
            "ATTACH 'x.db'",
            "COPY sessions TO 'out.csv'",
            "PRAGMA enable_profiling",
            "SET threads = 1",
            "SELECT * FROM read_csv('/etc/passwd')",
            "SELECT * FROM read_text('/etc/hosts')",
            "SELECT * FROM '/etc/passwd'",
            "SELECT * FROM sessions, 'secrets.csv'",
            "SELECT * FROM \"data.csv\"",
            "SELECT * FROM glob('*')",
            "SELECT getenv('HOME')",
            "INSTALL httpfs",
            "SELECT 1 /* unterminated",
        ] {
            assert!(check_query(q).is_err(), "should reject: {q}");
        }
    }

    #[test]
    fn expressions() {
        assert!(check_expr("device = 'mobile' AND cart_value > 100").is_ok());
        assert!(
            check_expr("session_id IN (SELECT session_id FROM errors WHERE kind = 'js')").is_ok()
        );
        assert!(check_expr("1=1; DROP TABLE sessions").is_err());
        assert!(check_expr("1) OR (1").is_err());
        assert!(check_expr("x IN (SELECT * FROM read_parquet('a'))").is_err());
    }
}
