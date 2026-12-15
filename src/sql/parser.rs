use super::{
    lexer::{Kind, Token, tokens},
    *,
};
use crate::{Column, DataType, Value};
pub fn parse(sql: &str) -> SqlResult<Statement> {
    let mut p = Parser {
        tokens: tokens(sql)?,
        pos: 0,
        budget: 0,
    };
    let s = p.statement()?;
    p.take(";");
    if p.peek().kind != Kind::End {
        return p.fail("unexpected trailing input");
    }
    Ok(s)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    budget: usize,
}
impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos]
    }
    fn fail<T>(&self, message: &str) -> SqlResult<T> {
        Err(syntax(self.peek().at, message))
    }
    fn word(&self) -> &str {
        let t = self.peek();
        if matches!(t.kind, Kind::Word | Kind::Symbol) {
            &t.text
        } else {
            ""
        }
    }
    fn take(&mut self, w: &str) -> bool {
        if self.word() == w {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn need(&mut self, w: &str) -> SqlResult<()> {
        if self.take(w) {
            Ok(())
        } else {
            self.fail(&format!("expected {w}"))
        }
    }
    fn ident(&self) -> bool {
        self.peek().kind == Kind::Quoted
            || self.peek().kind == Kind::Word
                && !matches!(
                    self.word(),
                    "select"
                        | "update"
                        | "delete"
                        | "insert"
                        | "create"
                        | "from"
                        | "where"
                        | "as"
                        | "group"
                        | "by"
                        | "having"
                        | "order"
                        | "asc"
                        | "desc"
                        | "limit"
                        | "offset"
                        | "inner"
                        | "join"
                        | "on"
                        | "left"
                        | "right"
                        | "cross"
                        | "outer"
                        | "full"
                        | "null"
                        | "true"
                        | "false"
                        | "and"
                        | "or"
                        | "not"
                        | "is"
                        | "values"
                        | "set"
                        | "union"
                        | "distinct"
                        | "into"
                        | "returning"
                        | "unique"
                        | "primary"
                        | "table"
                        | "index"
                        | "drop"
                        | "explain"
                        | "with"
                        | "over"
                        | "window"
                        | "except"
                        | "intersect"
                        | "between"
                        | "like"
                        | "in"
                )
    }
    fn name(&mut self) -> SqlResult<String> {
        if !self.ident() || self.peek().text.is_empty() {
            return self.fail("expected identifier");
        }
        self.pos += 1;
        Ok(self.tokens[self.pos - 1].text.clone())
    }
    fn alias(&mut self) -> SqlResult<Option<String>> {
        if self.take("as") || self.ident() {
            Ok(Some(self.name()?))
        } else {
            Ok(None)
        }
    }
    fn source(&mut self) -> SqlResult<Source> {
        Ok(Source {
            name: self.name()?,
            alias: self.alias()?,
        })
    }
    fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> SqlResult<T>) -> SqlResult<Vec<T>> {
        let mut items = vec![f(self)?];
        while self.take(",") {
            items.push(f(self)?);
        }
        Ok(items)
    }
    fn parens<T>(&mut self, f: impl FnMut(&mut Self) -> SqlResult<T>) -> SqlResult<Vec<T>> {
        self.need("(")?;
        let values = self.list(f)?;
        self.need(")")?;
        Ok(values)
    }
    fn integer(&mut self) -> SqlResult<usize> {
        if self.peek().kind != Kind::Number {
            return self.fail("expected nonnegative integer");
        }
        let n = self
            .peek()
            .text
            .parse()
            .map_err(|_| syntax(self.peek().at, "integer out of range"))?;
        self.pos += 1;
        Ok(n)
    }
    fn filter(&mut self) -> SqlResult<Option<Raw>> {
        if self.take("where") {
            Ok(Some(self.expr()?))
        } else {
            Ok(None)
        }
    }
    fn statement(&mut self) -> SqlResult<Statement> {
        if self.take("begin") {
            self.take("transaction");
            if self.take("read") {
                self.need("only")?;
                return Ok(Statement::BeginReadOnly);
            }
            return Ok(Statement::Begin);
        }
        if self.take("commit") {
            return Ok(Statement::Commit);
        }
        if self.take("rollback") {
            return Ok(Statement::Rollback);
        }
        if self.take("create") {
            if self.take("table") {
                let name = self.name()?;
                let cols = self.parens(|p| {
                    let n = p.name()?;
                    let ty = if p.take("integer") || p.take("int") {
                        DataType::Integer
                    } else if p.take("text") {
                        DataType::Text
                    } else if p.take("boolean") || p.take("bool") {
                        DataType::Boolean
                    } else {
                        return p.fail("expected INTEGER, TEXT or BOOLEAN");
                    };
                    let required = p.take("not");
                    if required {
                        p.need("null")?;
                    } else {
                        p.take("null");
                    }
                    Ok(Column::new(n, ty, !required))
                })?;
                return Ok(Statement::Create(name, cols));
            }
            let unique = self.take("unique");
            self.need("index")?;
            let name = self.name()?;
            self.need("on")?;
            let table = self.name()?;
            self.need("(")?;
            let col = self.name()?;
            self.need(")")?;
            return Ok(Statement::Index(name, table, col, unique));
        }
        if self.take("drop") {
            self.need("index")?;
            return Ok(Statement::Drop(self.name()?));
        }
        if self.take("insert") {
            self.need("into")?;
            let name = self.name()?;
            let cols = if self.word() == "(" {
                Some(self.parens(Self::name)?)
            } else {
                None
            };
            self.need("values")?;
            return Ok(Statement::Insert(
                name,
                cols,
                self.list(|p| p.parens(Self::expr))?,
            ));
        }
        if self.take("update") {
            let name = self.name()?;
            self.need("set")?;
            let assignments = self.list(|p| {
                let n = p.name()?;
                p.need("=")?;
                Ok((n, p.expr()?))
            })?;
            return Ok(Statement::Update(name, assignments, self.filter()?));
        }
        if self.take("delete") {
            self.need("from")?;
            return Ok(Statement::Delete(self.name()?, self.filter()?));
        }
        let explain = self.take("explain");
        self.need("select")?;
        Ok(Statement::Select(Box::new(self.select()?), explain))
    }

    fn select(&mut self) -> SqlResult<Select> {
        let projections = self.list(|p| {
            if p.take("*") {
                Ok((None, None))
            } else {
                Ok((Some(p.expr()?), p.alias()?))
            }
        })?;
        let mut q = Select {
            projections,
            ..Default::default()
        };
        if self.take("from") {
            q.from = Some(self.source()?);
            while self.word() == "inner" || self.word() == "join" {
                if q.joins.len() >= 8 {
                    return self.fail("at most eight joins");
                }
                self.take("inner");
                self.need("join")?;
                let other = self.source()?;
                self.need("on")?;
                q.joins.push((other, self.expr()?));
            }
        }
        q.filter = self.filter()?;
        if self.take("group") {
            self.need("by")?;
            q.group = self.list(Self::expr)?;
        }
        if self.take("having") {
            q.having = Some(self.expr()?);
        }
        if self.take("order") {
            self.need("by")?;
            q.order = self.list(|p| {
                let e = p.expr()?;
                let desc = p.take("desc");
                if !desc {
                    p.take("asc");
                }
                Ok((e, desc))
            })?;
        }
        if self.take("limit") {
            q.limit = Some(self.integer()?);
        }
        if self.take("offset") {
            q.offset = self.integer()?;
        }
        Ok(q)
    }
    fn expr(&mut self) -> SqlResult<Raw> {
        self.budget = 96;
        self.pratt(0, 0)
    }
    fn pratt(&mut self, min: u8, depth: usize) -> SqlResult<Raw> {
        use Op::*;
        if depth >= 32 || self.budget == 0 {
            return self.fail("expression too complex");
        }
        self.budget -= 1;
        let mut lhs = if self.take("not") {
            Expr::Unary(Not, Box::new(self.pratt(3, depth + 1)?))
        } else if self.take("-") {
            if self.peek().kind == Kind::Number && self.peek().text == "9223372036854775808" {
                self.pos += 1;
                Expr::Literal(Value::Int(i64::MIN))
            } else {
                Expr::Unary(Neg, Box::new(self.pratt(7, depth + 1)?))
            }
        } else if self.take("+") {
            Expr::Unary(Pos, Box::new(self.pratt(7, depth + 1)?))
        } else if self.take("(") {
            let e = self.pratt(0, depth + 1)?;
            self.need(")")?;
            e
        } else if self.take("null") {
            Expr::Literal(Value::Null)
        } else if self.take("true") {
            Expr::Literal(Value::Bool(true))
        } else if self.take("false") {
            Expr::Literal(Value::Bool(false))
        } else if self.peek().kind == Kind::Text {
            self.pos += 1;
            Expr::Literal(Value::String(self.tokens[self.pos - 1].text.clone()))
        } else if self.peek().kind == Kind::Number {
            let n = self
                .peek()
                .text
                .parse()
                .map_err(|_| syntax(self.peek().at, "integer out of range"))?;
            self.pos += 1;
            Expr::Literal(Value::Int(n))
        } else {
            let name = self.name()?;
            if self.take("(") {
                let f = match name.as_str() {
                    "count" => Func::Count,
                    "sum" => Func::Sum,
                    "min" => Func::Min,
                    "max" => Func::Max,
                    "avg" => Func::Avg,
                    _ => return self.fail("unsupported function"),
                };
                let arg = if self.take("*") {
                    None
                } else {
                    Some(Box::new(self.pratt(0, depth + 1)?))
                };
                self.need(")")?;
                Expr::Aggregate(f, arg)
            } else if self.take(".") {
                Expr::Column(Name(Some(name), self.name()?))
            } else {
                Expr::Column(Name(None, name))
            }
        };
        let mut compared = false;
        loop {
            let (op, prec) = match self.word() {
                "or" => (Or, 1),
                "and" => (And, 2),
                "=" => (Eq, 4),
                "!=" | "<>" => (Ne, 4),
                "<" => (Lt, 4),
                "<=" => (Le, 4),
                ">" => (Gt, 4),
                ">=" => (Ge, 4),
                "is" => (IsNull, 4),
                "+" => (Add, 5),
                "-" => (Sub, 5),
                "*" => (Mul, 6),
                "/" => (Div, 6),
                "%" => (Rem, 6),
                _ => break,
            };
            if prec < min {
                break;
            }
            if prec == 4 && compared {
                return self.fail("use parentheses for chained comparisons");
            }
            compared = prec == 4;
            self.pos += 1;
            if op == IsNull {
                let negate = self.take("not");
                self.need("null")?;
                lhs = Expr::Unary(if negate { NotNull } else { IsNull }, Box::new(lhs));
            } else {
                let rhs = self.pratt(prec + 1, depth + 1)?;
                lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
            }
        }
        Ok(lhs)
    }
}
