//! The same expression compiler is used by the Web API and the MCP server.
type Predicate = (String, Vec<String>);
pub(crate) const COLLECTION_FILTER: &str = "a.id IN (SELECT asset_id FROM collection_members WHERE collection_id=(SELECT id FROM active_collections WHERE name=?))";

#[derive(Debug, PartialEq)]
enum Token {
    Word(String),
    And,
    Or,
    Not,
    Open,
    Close,
}
enum Expr {
    Term(String),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
}

fn tokens(input: &str) -> Result<Vec<Token>, String> {
    let mut input = input.chars().peekable();
    let mut result = Vec::new();
    while let Some(c) = input.peek().copied() {
        if c.is_whitespace() {
            input.next();
            continue;
        }
        if c == '(' || c == ')' {
            input.next();
            result.push(if c == '(' { Token::Open } else { Token::Close });
            continue;
        }
        let mut word = String::new();
        let mut quoted = false;
        while let Some(c) = input.peek().copied() {
            if c.is_whitespace() || matches!(c, '(' | ')') {
                break;
            }
            input.next();
            if c != '"' {
                word.push(c);
                continue;
            }
            quoted = true;
            loop {
                match input.next() {
                    None => return Err("引号未闭合".into()),
                    Some('"') => break,
                    Some('\\') if matches!(input.peek(), Some('"') | Some('\\')) => {
                        word.push(input.next().unwrap())
                    }
                    Some(v) => word.push(v),
                }
            }
        }
        result.push(match (quoted, word.to_ascii_uppercase().as_str()) {
            (false, "AND") => Token::And,
            (false, "OR") => Token::Or,
            (false, "NOT") => Token::Not,
            _ => Token::Word(word),
        });
    }
    Ok(result)
}

struct Parser {
    input: std::iter::Peekable<std::vec::IntoIter<Token>>,
}
impl Parser {
    fn alternative(&mut self) -> Result<Expr, String> {
        let mut expr = self.conjunction()?;
        while self.input.peek() == Some(&Token::Or) {
            self.input.next();
            expr = Expr::Or(Box::new(expr), Box::new(self.conjunction()?));
        }
        Ok(expr)
    }
    fn conjunction(&mut self) -> Result<Expr, String> {
        let mut expr = self.atom()?;
        while !matches!(
            self.input.peek(),
            None | Some(Token::Close) | Some(Token::Or)
        ) {
            if self.input.peek() == Some(&Token::And) {
                self.input.next();
            }
            expr = Expr::And(Box::new(expr), Box::new(self.atom()?));
        }
        Ok(expr)
    }
    fn atom(&mut self) -> Result<Expr, String> {
        match self.input.next() {
            Some(Token::Word(value)) if !value.is_empty() => Ok(Expr::Term(value)),
            Some(Token::Open) => {
                let inside = self.alternative()?;
                if self.input.next() != Some(Token::Close) {
                    return Err("缺少右括号".into());
                }
                Ok(inside)
            }
            Some(Token::Not) => Ok(Expr::Not(Box::new(self.atom()?))),
            _ => Err("此处需要关键词、字段条件或括号表达式".into()),
        }
    }
}

fn like_literal(text: &str) -> String {
    text.replace('\\', r"\\")
        .replace('%', r"\%")
        .replace('_', r"\_")
}

/// A bare tag can address a leaf by name. A qualified path addresses the hierarchy exactly.
/// Canonical names and aliases go through the same normalization.
pub(crate) fn tag_filter(tag: &str, descendants: bool) -> Predicate {
    // Resolve hierarchy and aliases once per distinct tag, then read the tag-to-asset index.
    let mut sql=String::from("a.id IN (SELECT tagged.asset_id FROM asset_tags tagged WHERE tagged.tag IN (
        SELECT t.name FROM tags t CROSS JOIN
        (SELECT lower(replace(coalesce((SELECT tag FROM tag_aliases WHERE alias=?),?),':','/')) AS p)
        WHERE ");
    let path = "lower(replace(t.name,':','/'))";
    let full = format!("('/'||{path}||'/')");
    if descendants {
        sql.push_str(&format!("CASE WHEN instr(p,'/')>0 THEN instr({full},'/'||p||'/')=1 ELSE instr({full},'/'||p||'/')>0 END"));
    } else {
        sql.push_str(&format!("CASE WHEN instr(p,'/')>0 THEN {path}=p ELSE substr({full},-length('/'||p||'/'))='/'||p||'/' END"));
    }
    sql.push_str("))");
    (sql, vec![tag.into(), tag.into()])
}

fn comparison(value: &str) -> (&str, &str) {
    for op in [">=", "<=", "!=", "=", ">", "<"] {
        if let Some(rest) = value.strip_prefix(op) {
            return (op, rest);
        }
    }
    ("=", value)
}

fn numeric(field: &str, sql: &str, value: &str) -> Result<Predicate, String> {
    let (op, v) = comparison(value);
    let parse = |s: &str| {
        s.parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|_| s.to_owned())
            .ok_or_else(|| format!("{field} 需要数值，收到 {s}"))
    };
    if let Some((lo, hi)) = v.split_once("..") {
        if op != "=" {
            return Err("区间与比较符不能重复使用".into());
        }
        return Ok((
            format!("({sql} BETWEEN CAST(? AS REAL) AND CAST(? AS REAL))"),
            vec![parse(lo)?, parse(hi)?],
        ));
    }
    Ok((format!("({sql} {op} CAST(? AS REAL))"), vec![parse(v)?]))
}

fn term(word: &str, descendants: bool) -> Result<Predicate, String> {
    let Some((key, value)) = word.split_once(':') else {
        let fts = format!("\"{}\"*", word.replace('"', "\"\""));
        let sql = "a.id IN (SELECT rowid FROM asset_fts WHERE asset_fts MATCH ?)";
        if word.chars().any(|c| c as u32 >= 0x3000) {
            return Ok((
                format!(
                    "({sql} OR instr(a.name,?)>0 OR instr(a.description,?)>0 OR instr(a.path,?)>0)"
                ),
                vec![fts, word.into(), word.into(), word.into()],
            ));
        }
        return Ok((sql.into(), vec![fts]));
    };
    if value.is_empty() {
        return Err(format!("{key} 缺少值"));
    }
    let key = key.to_lowercase();
    let equal = |col: &str, v: &str| {
        (
            format!("(coalesce({col},'') = ? COLLATE NOCASE)"),
            vec![v.into()],
        )
    };
    let contains = |col: &str| {
        (
            format!(r"{col} LIKE ? ESCAPE '\'"),
            vec![format!("%{}%", like_literal(value))],
        )
    };
    Ok(match key.as_str() {
        "type" | "kind" => equal("a.kind", value),
        "format" | "ext" => equal("a.format", value.trim_start_matches('.')),
        "name" => contains("a.name"),
        "path" => contains("a.path"),
        "description" => contains("a.description"),
        "license" => equal(
            "coalesce(json_extract(a.license,'$.type'),json_extract(a.metadata,'$.license'))",
            value,
        ),
        "engine" | "engine_version" | "source" | "review_status" | "resource_type" => {
            equal(&format!("json_extract(a.metadata,'$.{key}')"), value)
        }
        "status" => equal(
            "coalesce(json_extract(a.metadata,'$.status'),'available')",
            value,
        ),
        "tag" | "tag_exact" => tag_filter(value, key == "tag" && descendants),
        "rating" if matches!(value, "none" | "null" | "unrated" | "未评分") => {
            ("a.rating=0".into(), vec![])
        }
        "rating" => return numeric("rating", "a.rating", value),
        "size" | "size_bytes" => return numeric("size", "a.size_bytes", value),
        "width" | "height" | "vertices" | "triangles" | "meshes" | "materials" | "duration"
        | "channels" | "animations" | "asset_count" => {
            return numeric(&key, &format!("json_extract(a.metadata,'$.{key}')"), value);
        }
        "favorite" | "missing" => {
            let test = match value.to_lowercase().as_str() {
                "1" | "yes" | "true" => true,
                "0" | "no" | "false" => false,
                _ => return Err(format!("{key} 需要 true 或 false")),
            };
            let field = if key == "favorite" {
                "a.favorite"
            } else {
                "(coalesce(json_extract(a.metadata,'$.missing'),0) OR lower(json_extract(a.metadata,'$.status'))='missing')"
            };
            (format!("coalesce({field},0) = {}", i32::from(test)), vec![])
        }
        "collection" => (COLLECTION_FILTER.into(), vec![value.into()]),
        "project" => {
            let id = value
                .parse::<i64>()
                .map_err(|_| "project 需要项目 ID")?
                .to_string();
            ("a.id IN (SELECT asset_id FROM project_members WHERE project_id=CAST(? AS INTEGER))".into(),vec![id])
        }
        "root" => (
            "EXISTS (SELECT 1 FROM asset_files f WHERE f.asset_id=a.id AND f.root_id=?)".into(),
            vec![value.into()],
        ),
        "related" | "depends_on" | "contains" | "uses_texture" | "uses_material" | "variant_of"
        | "derived_from" => {
            let id = value
                .parse::<i64>()
                .map_err(|_| format!("{key} 需要资产 ID"))?
                .to_string();
            if key == "related" {
                ("EXISTS (SELECT 1 FROM relations r JOIN active_assets b ON b.id=CAST(? AS INTEGER) WHERE (r.source_id=a.id AND r.target_id=b.id) OR (r.target_id=a.id AND r.source_id=b.id))".into(),vec![id])
            } else {
                ("EXISTS (SELECT 1 FROM relations r JOIN active_assets b ON b.id=r.target_id WHERE r.source_id=a.id AND b.id=CAST(? AS INTEGER) AND r.kind=?)".into(),vec![id,key])
            }
        }
        "created" | "updated" | "created_at" | "updated_at" => {
            let (op, v) = comparison(value);
            let field = if key.starts_with("created") {
                "a.created_at"
            } else {
                "a.updated_at"
            };
            let valid = |s: &str| {
                s.len() >= 10
                    && s.as_bytes()[4] == b'-'
                    && s.as_bytes()[7] == b'-'
                    && s.bytes()
                        .all(|b| b.is_ascii_digit() || b"-:.TZ+ ".contains(&b))
            };
            if let Some((lo, hi)) = v.split_once("..") {
                if !valid(lo) || !valid(hi) || op != "=" {
                    return Err("日期范围格式为 YYYY-MM-DD..YYYY-MM-DD".into());
                }
                (
                    format!("date({field}) BETWEEN date(?) AND date(?)"),
                    vec![lo.into(), hi.into()],
                )
            } else {
                if !valid(v) {
                    return Err("日期格式为 YYYY-MM-DD 或 ISO 时间".into());
                }
                let func = if v.len() == 10 { "date" } else { "datetime" };
                (format!("{func}({field}) {op} {func}(?)"), vec![v.into()])
            }
        }
        _ => return Err(format!("未知查询字段 {key}")),
    })
}
fn build(expr: &Expr, descendants: bool) -> Result<Predicate, String> {
    match expr {
        Expr::Term(word) => term(word, descendants),
        Expr::Not(v) => {
            let (sql, args) = build(v, descendants)?;
            Ok((format!("NOT ({sql})"), args))
        }
        Expr::And(l, r) | Expr::Or(l, r) => {
            let (lhs, mut args) = build(l, descendants)?;
            let (rhs, more) = build(r, descendants)?;
            args.extend(more);
            let op = if matches!(expr, Expr::And(..)) {
                "AND"
            } else {
                "OR"
            };
            Ok((format!("({lhs} {op} {rhs})"), args))
        }
    }
}
pub(crate) fn compile(input: &str, include_descendants: bool) -> Result<Predicate, String> {
    let items = tokens(input)?;
    if items.is_empty() {
        return Ok(("1".into(), vec![]));
    }
    if items.len() > 256 {
        return Err("查询条件过多".into());
    }
    let mut parser = Parser {
        input: items.into_iter().peekable(),
    };
    let expr = parser.alternative()?;
    if parser.input.peek().is_some() {
        return Err("存在多余的右括号".into());
    }
    build(&expr, include_descendants)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compounds_and_validation() {
        let (_, args) = compile(
            r#"(name:"Pine Tree" OR tag:coast) AND NOT rating:1..3"#,
            true,
        )
        .unwrap();
        assert_eq!(args, ["%Pine Tree%", "coast", "coast", "1", "3"]);
        for q in [
            "rating:x",
            "(type:model",
            "type:model OR",
            "rating:2)",
            "x:y",
            "tag:\"a",
        ] {
            assert!(compile(q, true).is_err(), "{q}");
        }
    }
}

pub(crate) fn ranking_terms(input: &str) -> Option<String> {
    fn positive(expr: &Expr, negated: bool, keywords: &mut Vec<String>) {
        match expr {
            Expr::Term(word) if !negated && !word.contains(':') => {
                keywords.push(format!("\"{}\"*", word.replace('"', "\"\"")));
            }
            Expr::Term(_) => {}
            Expr::Not(inner) => positive(inner, !negated, keywords),
            Expr::And(left, right) | Expr::Or(left, right) => {
                positive(left, negated, keywords);
                positive(right, negated, keywords);
            }
        }
    }
    let mut parser = Parser {
        input: tokens(input).ok()?.into_iter().peekable(),
    };
    let expr = parser.alternative().ok()?;
    let mut terms = Vec::new();
    positive(&expr, false, &mut terms);
    (!terms.is_empty()).then(|| terms.join(" OR "))
}

/// Positive free-text expressions can be evaluated entirely inside FTS5.
pub(crate) fn fulltext_query(input: &str) -> Option<String> {
    fn terms(expr: &Expr) -> Option<String> {
        match expr {
            Expr::Term(word)
                if !word.contains(':') && word.chars().all(|c| (c as u32) < 0x3000) =>
            {
                Some(format!("\"{}\"*", word.replace('"', "\"\"")))
            }
            Expr::And(left, right) => Some(format!("({} AND {})", terms(left)?, terms(right)?)),
            Expr::Or(left, right) => Some(format!("({} OR {})", terms(left)?, terms(right)?)),
            _ => None,
        }
    }
    let mut parser = Parser {
        input: tokens(input).ok()?.into_iter().peekable(),
    };
    terms(&parser.alternative().ok()?)
}
