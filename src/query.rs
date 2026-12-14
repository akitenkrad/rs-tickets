//! Hand-written parser and SQL compiler for the supported JQL subset.

use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};
use rusqlite::types::Value as SqlValue;

use crate::error::{AppError, AppResult};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Field {
    Project,
    Key,
    IssueType,
    Hierarchy,
    Status,
    Category,
    Priority,
    Labels,
    Parent,
    Sprint,
    Due,
    Start,
    Created,
    Updated,
    Resolved,
    Summary,
    Description,
    Comment,
    Text,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CompareOp {
    Eq,
    NotEq,
    Greater,
    GreaterEq,
    Less,
    LessEq,
    Contains,
    NotContains,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum QueryValue {
    Literal { text: String, position: usize },
    Function { name: String, position: usize },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Expr {
    And(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
    Not(Box<Self>),
    Compare { field: Field, op: CompareOp, value: QueryValue },
    In { field: Field, negated: bool, values: Vec<QueryValue> },
    IsEmpty { field: Field, negated: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Direction {
    Asc,
    Desc,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OrderField {
    Key,
    Due,
    Start,
    Created,
    Updated,
    Resolved,
    Priority,
    Status,
    Summary,
    IssueType,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Order {
    pub field: OrderField,
    pub direction: Direction,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Query {
    pub filter: Option<Expr>,
    pub orders: Vec<Order>,
}

#[derive(Clone, Debug)]
enum TokenKind {
    Word(String),
    String(String),
    Operator(String),
    LeftParen,
    RightParen,
    Comma,
}

#[derive(Clone, Debug)]
struct Token {
    kind: TokenKind,
    position: usize,
}

impl Token {
    fn display(&self) -> String {
        match &self.kind {
            TokenKind::Word(value) | TokenKind::String(value) | TokenKind::Operator(value) => value.clone(),
            TokenKind::LeftParen => "(".to_owned(),
            TokenKind::RightParen => ")".to_owned(),
            TokenKind::Comma => ",".to_owned(),
        }
    }
}

pub(crate) fn parse(input: &str) -> AppResult<Query> {
    let tokens = lex(input)?;
    Parser {
        tokens,
        index: 0,
        input_len: input.chars().count(),
    }
    .parse_query()
}

/// Adds a filter to a validated query and optionally replaces its `ORDER BY` clause.
///
/// This keeps TUI-owned filters and sorting separate from the query the user edits.
pub(crate) fn compose(input: &str, additional_filter: Option<&str>, order_override: Option<&str>) -> AppResult<String> {
    parse(input)?;
    let (base_filter, base_order) = split_query(input)?;
    let filter = match additional_filter.filter(|filter| !filter.trim().is_empty()) {
        Some(additional) if base_filter.is_empty() => additional.trim().to_owned(),
        Some(additional) => format!("({base_filter}) AND ({})", additional.trim()),
        None => base_filter,
    };
    let order = order_override.map_or(base_order, |order| format!("ORDER BY {}", order.trim()));
    join_filter_order(filter, order)
}

/// Combines two complete validated queries with `AND` while keeping one `ORDER BY` clause.
pub(crate) fn combine_and(left: &str, right: &str, order_override: Option<&str>) -> AppResult<String> {
    parse(left)?;
    parse(right)?;
    let (left_filter, left_order) = split_query(left)?;
    let (right_filter, right_order) = split_query(right)?;
    let filter = match (left_filter.is_empty(), right_filter.is_empty()) {
        (true, true) => String::new(),
        (true, false) => right_filter,
        (false, true) => left_filter,
        (false, false) => format!("({left_filter}) AND ({right_filter})"),
    };
    let order = order_override.map_or_else(
        || if right_order.is_empty() { left_order } else { right_order },
        |order| format!("ORDER BY {}", order.trim()),
    );
    join_filter_order(filter, order)
}

fn split_query(input: &str) -> AppResult<(String, String)> {
    let tokens = lex(input)?;
    let order_position = tokens.windows(2).find_map(|pair| match (&pair[0].kind, &pair[1].kind) {
        (TokenKind::Word(order), TokenKind::Word(by)) if order.eq_ignore_ascii_case("ORDER") && by.eq_ignore_ascii_case("BY") => {
            Some(pair[0].position)
        }
        _ => None,
    });
    let order_byte = order_position.map(|position| input.char_indices().nth(position).map_or(input.len(), |(byte, _)| byte));
    Ok(order_byte.map_or_else(
        || (input.trim().to_owned(), String::new()),
        |byte| (input[..byte].trim().to_owned(), input[byte..].trim().to_owned()),
    ))
}

fn join_filter_order(filter: String, order: String) -> AppResult<String> {
    Ok(match (filter.is_empty(), order.is_empty()) {
        (true, true) => String::new(),
        (true, false) => order,
        (false, true) => filter,
        (false, false) => format!("{filter} {order}"),
    })
}

fn lex(input: &str) -> AppResult<Vec<Token>> {
    let characters = input.chars().collect::<Vec<_>>();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        if character.is_whitespace() {
            index += 1;
            continue;
        }
        let position = index;
        match character {
            '(' => {
                tokens.push(Token {
                    kind: TokenKind::LeftParen,
                    position,
                });
                index += 1;
            }
            ')' => {
                tokens.push(Token {
                    kind: TokenKind::RightParen,
                    position,
                });
                index += 1;
            }
            ',' => {
                tokens.push(Token {
                    kind: TokenKind::Comma,
                    position,
                });
                index += 1;
            }
            '\'' | '"' => {
                let quote = character;
                index += 1;
                let mut value = String::new();
                let mut closed = false;
                while index < characters.len() {
                    let current = characters[index];
                    if current == quote {
                        index += 1;
                        closed = true;
                        break;
                    }
                    if current == '\\' {
                        index += 1;
                        let Some(escaped) = characters.get(index).copied() else {
                            return Err(query_error(
                                characters.len(),
                                "end of input",
                                "escaped character",
                                "unfinished escape sequence",
                            ));
                        };
                        if escaped != '\\' && escaped != '\'' && escaped != '"' {
                            return Err(query_error(
                                index,
                                escaped.to_string(),
                                "\\\\, \\', or \\\"",
                                "unsupported escape sequence",
                            ));
                        }
                        value.push(escaped);
                        index += 1;
                    } else {
                        value.push(current);
                        index += 1;
                    }
                }
                if !closed {
                    return Err(query_error(characters.len(), "end of input", quote.to_string(), "unterminated string"));
                }
                tokens.push(Token {
                    kind: TokenKind::String(value),
                    position,
                });
            }
            '=' | '>' | '<' | '~' | '!' => {
                let mut operator = character.to_string();
                if let Some(next) = characters.get(index + 1).copied()
                    && matches!((character, next), ('!', '=') | ('!', '~') | ('>', '=') | ('<', '='))
                {
                    operator.push(next);
                    index += 1;
                }
                if operator == "!" {
                    return Err(query_error(position, operator, "!= or !~", "incomplete operator"));
                }
                tokens.push(Token {
                    kind: TokenKind::Operator(operator),
                    position,
                });
                index += 1;
            }
            _ => {
                let mut value = String::new();
                while let Some(current) = characters.get(index).copied() {
                    if current.is_whitespace() || matches!(current, '(' | ')' | ',' | '=' | '>' | '<' | '~' | '!' | '\'' | '"') {
                        break;
                    }
                    value.push(current);
                    index += 1;
                }
                tokens.push(Token {
                    kind: TokenKind::Word(value),
                    position,
                });
            }
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    index: usize,
    input_len: usize,
}

impl Parser {
    fn parse_query(mut self) -> AppResult<Query> {
        let filter = if self.tokens.is_empty() || self.peek_keyword("ORDER") {
            None
        } else {
            Some(self.parse_or()?)
        };
        let mut orders = Vec::new();
        if self.consume_keyword("ORDER") {
            self.expect_keyword("BY")?;
            loop {
                orders.push(self.parse_order()?);
                if !self.consume_kind(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
            }
        }
        if let Some(token) = self.peek() {
            return Err(query_error(token.position, token.display(), "end of input", "unexpected trailing input"));
        }
        Ok(Query { filter, orders })
    }

    fn parse_or(&mut self) -> AppResult<Expr> {
        let mut expression = self.parse_and()?;
        while self.consume_keyword("OR") {
            expression = Expr::Or(Box::new(expression), Box::new(self.parse_and()?));
        }
        Ok(expression)
    }

    fn parse_and(&mut self) -> AppResult<Expr> {
        let mut expression = self.parse_unary()?;
        while self.consume_keyword("AND") {
            expression = Expr::And(Box::new(expression), Box::new(self.parse_unary()?));
        }
        Ok(expression)
    }

    fn parse_unary(&mut self) -> AppResult<Expr> {
        if self.consume_keyword("NOT") {
            return Ok(Expr::Not(Box::new(self.parse_unary()?)));
        }
        if self.consume_kind(|kind| matches!(kind, TokenKind::LeftParen)) {
            let expression = self.parse_or()?;
            self.expect_kind(")", |kind| matches!(kind, TokenKind::RightParen))?;
            return Ok(expression);
        }
        self.parse_clause()
    }

    fn parse_clause(&mut self) -> AppResult<Expr> {
        let field_token = self.next().ok_or_else(|| self.end_error("field", "missing clause"))?;
        let TokenKind::Word(field_name) = &field_token.kind else {
            return Err(query_error(
                field_token.position,
                field_token.display(),
                "field",
                "a clause must start with a field",
            ));
        };
        let field = parse_field(field_name).ok_or_else(|| query_error(field_token.position, field_name, "supported field", "unknown field"))?;

        let negated_in = if self.consume_keyword("NOT") {
            self.expect_keyword("IN")?;
            true
        } else if self.consume_keyword("IN") {
            false
        } else {
            if self.consume_keyword("IS") {
                let negated = self.consume_keyword("NOT");
                if !(self.consume_keyword("EMPTY") || self.consume_keyword("NULL")) {
                    return Err(self.current_error("EMPTY or NULL", "IS must be followed by EMPTY or NULL"));
                }
                if !supports_empty(field) {
                    return Err(query_error(
                        field_token.position,
                        field_name,
                        expected_operators(field),
                        "field does not support IS EMPTY",
                    ));
                }
                return Ok(Expr::IsEmpty { field, negated });
            }
            let operator_token = self.next().ok_or_else(|| self.end_error(expected_operators(field), "missing operator"))?;
            let TokenKind::Operator(operator) = &operator_token.kind else {
                return Err(query_error(
                    operator_token.position,
                    operator_token.display(),
                    expected_operators(field),
                    "operator is not valid for field",
                ));
            };
            let Some(operator) = parse_operator(operator) else {
                return Err(query_error(
                    operator_token.position,
                    operator,
                    expected_operators(field),
                    "unknown operator",
                ));
            };
            if !supports_operator(field, operator) {
                return Err(query_error(
                    operator_token.position,
                    operator_token.display(),
                    expected_operators(field),
                    "operator is not valid for field",
                ));
            }
            let value = self.parse_value()?;
            validate_value(field, &value)?;
            return Ok(Expr::Compare { field, op: operator, value });
        };

        if !supports_in(field) {
            return Err(query_error(
                field_token.position,
                field_name,
                expected_operators(field),
                "field does not support IN",
            ));
        }
        let values = if self.consume_kind(|kind| matches!(kind, TokenKind::LeftParen)) {
            let mut values = vec![self.parse_value()?];
            while self.consume_kind(|kind| matches!(kind, TokenKind::Comma)) {
                values.push(self.parse_value()?);
            }
            self.expect_kind(")", |kind| matches!(kind, TokenKind::RightParen))?;
            values
        } else {
            let value = self.parse_value()?;
            if !matches!(value, QueryValue::Function { .. }) {
                return Err(value_error(&value, "(", "IN values must be parenthesized"));
            }
            vec![value]
        };
        for value in &values {
            validate_value(field, value)?;
        }
        Ok(Expr::In {
            field,
            negated: negated_in,
            values,
        })
    }

    fn parse_order(&mut self) -> AppResult<Order> {
        let token = self.next().ok_or_else(|| self.end_error("order field", "missing ORDER BY field"))?;
        let TokenKind::Word(name) = &token.kind else {
            return Err(query_error(token.position, token.display(), "order field", "invalid ORDER BY field"));
        };
        let field = parse_order_field(name).ok_or_else(|| query_error(token.position, name, "sortable field", "field cannot be used in ORDER BY"))?;
        let direction = if self.consume_keyword("DESC") {
            Direction::Desc
        } else {
            self.consume_keyword("ASC");
            Direction::Asc
        };
        Ok(Order { field, direction })
    }

    fn parse_value(&mut self) -> AppResult<QueryValue> {
        let token = self.next().ok_or_else(|| self.end_error("value", "missing value"))?;
        match &token.kind {
            TokenKind::String(text) => Ok(QueryValue::Literal {
                text: text.clone(),
                position: token.position,
            }),
            TokenKind::Word(text) => {
                let text = text.clone();
                let position = token.position;
                if self.consume_kind(|kind| matches!(kind, TokenKind::LeftParen)) {
                    self.expect_kind(")", |kind| matches!(kind, TokenKind::RightParen))?;
                    Ok(QueryValue::Function { name: text, position })
                } else {
                    Ok(QueryValue::Literal { text, position })
                }
            }
            _ => Err(query_error(token.position, token.display(), "value", "invalid value")),
        }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.index)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.index).cloned();
        if token.is_some() {
            self.index += 1;
        }
        token
    }

    fn peek_keyword(&self, keyword: &str) -> bool {
        self.peek()
            .is_some_and(|token| matches!(&token.kind, TokenKind::Word(value) if value.eq_ignore_ascii_case(keyword)))
    }

    fn consume_keyword(&mut self, keyword: &str) -> bool {
        if self.peek_keyword(keyword) {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn expect_keyword(&mut self, keyword: &str) -> AppResult<()> {
        if self.consume_keyword(keyword) {
            Ok(())
        } else {
            Err(self.current_error(keyword, "missing keyword"))
        }
    }

    fn consume_kind(&mut self, predicate: impl FnOnce(&TokenKind) -> bool) -> bool {
        if self.peek().is_some_and(|token| predicate(&token.kind)) {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn expect_kind(&mut self, expected: &str, predicate: impl FnOnce(&TokenKind) -> bool) -> AppResult<()> {
        if self.consume_kind(predicate) {
            Ok(())
        } else {
            Err(self.current_error(expected, "missing delimiter"))
        }
    }

    fn current_error(&self, expected: impl Into<String>, reason: impl Into<String>) -> AppError {
        let expected = expected.into();
        let reason = reason.into();
        match self.peek() {
            Some(token) => query_error(token.position, token.display(), expected, reason),
            None => self.end_error(expected, reason),
        }
    }

    fn end_error(&self, expected: impl Into<String>, reason: impl Into<String>) -> AppError {
        query_error(self.input_len, "end of input", expected, reason)
    }
}

fn query_error(position: usize, found: impl Into<String>, expected: impl Into<String>, reason: impl Into<String>) -> AppError {
    AppError::Query {
        position,
        found: found.into(),
        expected: expected.into(),
        reason: reason.into(),
    }
}

fn value_error(value: &QueryValue, expected: impl Into<String>, reason: impl Into<String>) -> AppError {
    match value {
        QueryValue::Literal { text, position } => query_error(*position, text, expected, reason),
        QueryValue::Function { name, position } => query_error(*position, name, expected, reason),
    }
}

fn parse_field(value: &str) -> Option<Field> {
    match value.to_ascii_lowercase().as_str() {
        "project" => Some(Field::Project),
        "key" | "issuekey" | "id" => Some(Field::Key),
        "issuetype" | "type" => Some(Field::IssueType),
        "hierarchy" | "issuetype.hierarchylevel" => Some(Field::Hierarchy),
        "status" => Some(Field::Status),
        "statuscategory" | "category" => Some(Field::Category),
        "priority" => Some(Field::Priority),
        "labels" | "label" => Some(Field::Labels),
        "parent" => Some(Field::Parent),
        "sprint" => Some(Field::Sprint),
        "due" | "duedate" => Some(Field::Due),
        "start" | "startdate" => Some(Field::Start),
        "created" => Some(Field::Created),
        "updated" => Some(Field::Updated),
        "resolved" | "resolutiondate" => Some(Field::Resolved),
        "summary" => Some(Field::Summary),
        "description" => Some(Field::Description),
        "comment" => Some(Field::Comment),
        "text" => Some(Field::Text),
        _ => None,
    }
}

fn parse_order_field(value: &str) -> Option<OrderField> {
    match value.to_ascii_lowercase().as_str() {
        "key" | "issuekey" | "id" => Some(OrderField::Key),
        "due" | "duedate" => Some(OrderField::Due),
        "start" | "startdate" => Some(OrderField::Start),
        "created" => Some(OrderField::Created),
        "updated" => Some(OrderField::Updated),
        "resolved" | "resolutiondate" => Some(OrderField::Resolved),
        "priority" => Some(OrderField::Priority),
        "status" => Some(OrderField::Status),
        "summary" => Some(OrderField::Summary),
        "issuetype" | "type" => Some(OrderField::IssueType),
        _ => None,
    }
}

fn parse_operator(value: &str) -> Option<CompareOp> {
    match value {
        "=" => Some(CompareOp::Eq),
        "!=" => Some(CompareOp::NotEq),
        ">" => Some(CompareOp::Greater),
        ">=" => Some(CompareOp::GreaterEq),
        "<" => Some(CompareOp::Less),
        "<=" => Some(CompareOp::LessEq),
        "~" => Some(CompareOp::Contains),
        "!~" => Some(CompareOp::NotContains),
        _ => None,
    }
}

fn supports_operator(field: Field, operator: CompareOp) -> bool {
    match field {
        Field::Project | Field::IssueType | Field::Status | Field::Category | Field::Priority | Field::Parent | Field::Sprint => {
            matches!(operator, CompareOp::Eq | CompareOp::NotEq)
        }
        Field::Key | Field::Hierarchy | Field::Due | Field::Start | Field::Created | Field::Updated | Field::Resolved => {
            matches!(
                operator,
                CompareOp::Eq | CompareOp::NotEq | CompareOp::Greater | CompareOp::GreaterEq | CompareOp::Less | CompareOp::LessEq
            )
        }
        Field::Labels => matches!(operator, CompareOp::Eq | CompareOp::NotEq),
        Field::Summary | Field::Description | Field::Comment => matches!(operator, CompareOp::Contains | CompareOp::NotContains),
        Field::Text => operator == CompareOp::Contains,
    }
}

fn supports_in(field: Field) -> bool {
    matches!(
        field,
        Field::Project
            | Field::Key
            | Field::IssueType
            | Field::Status
            | Field::Category
            | Field::Priority
            | Field::Labels
            | Field::Parent
            | Field::Sprint
    )
}

fn supports_empty(field: Field) -> bool {
    matches!(
        field,
        Field::Priority | Field::Labels | Field::Parent | Field::Sprint | Field::Due | Field::Start | Field::Resolved
    )
}

fn expected_operators(field: Field) -> &'static str {
    match field {
        Field::Project | Field::IssueType | Field::Status | Field::Category => "=, !=, IN, or NOT IN",
        Field::Key => "=, !=, >, >=, <, <=, IN, or NOT IN",
        Field::Hierarchy => "=, !=, >, >=, <, or <=",
        Field::Priority | Field::Parent | Field::Sprint => "=, !=, IN, NOT IN, or IS EMPTY",
        Field::Labels => "=, !=, IN, NOT IN, or IS EMPTY",
        Field::Due | Field::Start | Field::Resolved => "=, !=, >, >=, <, <=, or IS EMPTY",
        Field::Created | Field::Updated => "=, !=, >, >=, <, or <=",
        Field::Summary | Field::Description | Field::Comment => "~ or !~",
        Field::Text => "~",
    }
}

fn validate_value(field: Field, value: &QueryValue) -> AppResult<()> {
    let QueryValue::Function { name, position } = value else {
        return Ok(());
    };
    let supported = match field {
        Field::Sprint => ["opensprints", "closedsprints", "futuresprints"].contains(&name.to_ascii_lowercase().as_str()),
        Field::Due | Field::Start | Field::Created | Field::Updated | Field::Resolved => {
            ["now", "startofday", "endofday"].contains(&name.to_ascii_lowercase().as_str())
        }
        _ => false,
    };
    if supported {
        Ok(())
    } else {
        Err(query_error(*position, name, "supported function", "unknown function"))
    }
}

pub(crate) struct CompiledQuery {
    pub where_sql: String,
    pub params: Vec<SqlValue>,
    pub order_sql: String,
}

pub(crate) fn compile(query: &Query, now: Timestamp) -> AppResult<CompiledQuery> {
    let mut compiler = Compiler { params: Vec::new(), now };
    let where_sql = query
        .filter
        .as_ref()
        .map(|expression| compiler.expression(expression))
        .transpose()?
        .unwrap_or_else(|| "1 = 1".to_owned());
    let order_sql = compile_order(&query.orders);
    Ok(CompiledQuery {
        where_sql,
        params: compiler.params,
        order_sql,
    })
}

struct Compiler {
    params: Vec<SqlValue>,
    now: Timestamp,
}

impl Compiler {
    fn expression(&mut self, expression: &Expr) -> AppResult<String> {
        match expression {
            Expr::And(left, right) => Ok(format!("({} AND {})", self.expression(left)?, self.expression(right)?)),
            Expr::Or(left, right) => Ok(format!("({} OR {})", self.expression(left)?, self.expression(right)?)),
            Expr::Not(inner) => Ok(format!("(NOT {})", self.expression(inner)?)),
            Expr::Compare { field, op, value } => self.compare(*field, *op, value),
            Expr::In { field, negated, values } => self.in_values(*field, *negated, values),
            Expr::IsEmpty { field, negated } => Ok(self.empty(*field, *negated)),
        }
    }

    fn compare(&mut self, field: Field, operator: CompareOp, value: &QueryValue) -> AppResult<String> {
        match field {
            Field::Labels => {
                let value = self.literal(value)?;
                let placeholder = self.bind(value);
                let exists = format!("EXISTS (SELECT 1 FROM labels ql WHERE ql.issue_key = i.key AND LOWER(ql.label) = LOWER({placeholder}))");
                Ok(if operator == CompareOp::Eq { exists } else { format!("NOT {exists}") })
            }
            Field::IssueType => self.issue_type(operator, value),
            Field::Category => {
                let normalized = normalize_category(&self.literal(value)?);
                self.simple_compare("s.category", operator, normalized)
            }
            Field::Hierarchy => {
                let literal = self.literal(value)?;
                let number = literal
                    .parse::<i64>()
                    .map_err(|_| value_error(value, "integer", "hierarchy requires an integer"))?;
                self.simple_compare("it.hierarchy", operator, number)
            }
            Field::Project | Field::Key | Field::Parent if matches!(operator, CompareOp::Eq | CompareOp::NotEq) => {
                self.aliased_identifier_compare(field, operator, value)
            }
            Field::Key if matches!(operator, CompareOp::Greater | CompareOp::GreaterEq | CompareOp::Less | CompareOp::LessEq) => {
                let literal = self.literal(value)?;
                let (project, sequence) = parse_key(&literal).ok_or_else(|| value_error(value, "issue key", "invalid issue key"))?;
                let project = self.bind(project);
                let sequence = self.bind(sequence);
                Ok(format!(
                    "(LOWER(i.project_key) = LOWER({project}) AND i.seq {} {sequence})",
                    sql_operator(operator)
                ))
            }
            Field::Due | Field::Start | Field::Created | Field::Updated | Field::Resolved => self.date_compare(field, operator, value),
            Field::Summary | Field::Description | Field::Comment | Field::Text => self.text_compare(field, operator, value),
            Field::Sprint => self.sprint_compare(operator, value),
            _ => {
                let expression = field_expression(field);
                let literal = self.literal(value)?;
                if matches!(field, Field::Project | Field::Key | Field::Status | Field::Priority | Field::Parent) {
                    self.case_insensitive_compare(expression, operator, literal)
                } else {
                    self.simple_compare(expression, operator, literal)
                }
            }
        }
    }

    fn in_values(&mut self, field: Field, negated: bool, values: &[QueryValue]) -> AppResult<String> {
        match field {
            Field::Labels => {
                let placeholders = values
                    .iter()
                    .map(|value| self.literal(value).map(|value| self.bind(value)))
                    .collect::<AppResult<Vec<_>>>()?;
                let exists = format!(
                    "EXISTS (SELECT 1 FROM labels ql WHERE ql.issue_key = i.key AND LOWER(ql.label) IN ({}))",
                    placeholders
                        .iter()
                        .map(|placeholder| format!("LOWER({placeholder})"))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                Ok(if negated { format!("NOT {exists}") } else { exists })
            }
            Field::IssueType => {
                let parts = values
                    .iter()
                    .map(|value| self.issue_type(CompareOp::Eq, value))
                    .collect::<AppResult<Vec<_>>>()?;
                let combined = format!("({})", parts.join(" OR "));
                Ok(if negated { format!("NOT {combined}") } else { combined })
            }
            Field::Sprint => self.sprint_in(negated, values),
            Field::Project | Field::Key | Field::Parent => self.aliased_identifier_in(field, negated, values),
            Field::Category => {
                let placeholders = values
                    .iter()
                    .map(|value| self.literal(value).map(|value| self.bind(normalize_category(&value))))
                    .collect::<AppResult<Vec<_>>>()?;
                Ok(format!(
                    "s.category {}IN ({})",
                    if negated { "NOT " } else { "" },
                    placeholders.join(", ")
                ))
            }
            _ => {
                let expression = field_expression(field);
                let placeholders = values
                    .iter()
                    .map(|value| self.literal(value).map(|value| self.bind(value)))
                    .collect::<AppResult<Vec<_>>>()?;
                let lowered = matches!(field, Field::Project | Field::Key | Field::Status | Field::Priority | Field::Parent);
                if lowered {
                    Ok(format!(
                        "LOWER({expression}) {}IN ({})",
                        if negated { "NOT " } else { "" },
                        placeholders
                            .iter()
                            .map(|placeholder| format!("LOWER({placeholder})"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ))
                } else {
                    Ok(format!(
                        "{expression} {}IN ({})",
                        if negated { "NOT " } else { "" },
                        placeholders.join(", ")
                    ))
                }
            }
        }
    }

    fn empty(&self, field: Field, negated: bool) -> String {
        let empty = match field {
            Field::Labels => "NOT EXISTS (SELECT 1 FROM labels ql WHERE ql.issue_key = i.key)".to_owned(),
            Field::Sprint => "NOT EXISTS (SELECT 1 FROM sprint_issues qsi JOIN sprints qsp ON qsp.id = qsi.sprint_id WHERE qsi.issue_key = CASE WHEN it.hierarchy = -1 THEN i.parent_key ELSE i.key END AND qsi.removed_at IS NULL AND qsp.state IN ('future', 'active'))".to_owned(),
            _ => format!("{} IS NULL", field_expression(field)),
        };
        if negated { format!("NOT ({empty})") } else { empty }
    }

    fn issue_type(&mut self, operator: CompareOp, value: &QueryValue) -> AppResult<String> {
        let placeholder = self.bind(self.literal(value)?);
        let matches = format!(
            "(LOWER(i.issue_type) = LOWER({placeholder}) OR EXISTS (SELECT 1 FROM issue_type_aliases qita WHERE qita.project_key = i.project_key AND qita.type_name = i.issue_type AND LOWER(qita.alias) = LOWER({placeholder})))"
        );
        Ok(if operator == CompareOp::Eq { matches } else { format!("NOT {matches}") })
    }

    fn aliased_identifier_compare(&mut self, field: Field, operator: CompareOp, value: &QueryValue) -> AppResult<String> {
        let placeholder = self.bind(self.literal(value)?);
        let (expression, aliases, target) = alias_expressions(field);
        let matches = format!(
            "(LOWER({expression}) = LOWER({placeholder}) OR EXISTS (SELECT 1 FROM {aliases} qa WHERE qa.{target} = {expression} AND LOWER(qa.alias) = LOWER({placeholder})))"
        );
        Ok(if operator == CompareOp::Eq { matches } else { format!("NOT {matches}") })
    }

    fn aliased_identifier_in(&mut self, field: Field, negated: bool, values: &[QueryValue]) -> AppResult<String> {
        let placeholders = values
            .iter()
            .map(|value| self.literal(value).map(|value| self.bind(value)))
            .collect::<AppResult<Vec<_>>>()?;
        let lowered = placeholders
            .iter()
            .map(|placeholder| format!("LOWER({placeholder})"))
            .collect::<Vec<_>>()
            .join(", ");
        let (expression, aliases, target) = alias_expressions(field);
        let matches = format!(
            "(LOWER({expression}) IN ({lowered}) OR EXISTS (SELECT 1 FROM {aliases} qa WHERE qa.{target} = {expression} AND LOWER(qa.alias) IN ({lowered})))"
        );
        Ok(if negated { format!("NOT {matches}") } else { matches })
    }

    fn date_compare(&mut self, field: Field, operator: CompareOp, value: &QueryValue) -> AppResult<String> {
        let timestamp = matches!(field, Field::Created | Field::Updated | Field::Resolved);
        let resolved = resolve_date_value(value, self.now, timestamp)?;
        let expression = field_expression(field);
        if timestamp && operator == CompareOp::Eq && resolved.day_range {
            let start = self.bind(resolved.value);
            let end = self.bind(resolved.end.expect("day ranges always have an end"));
            return Ok(format!("({expression} >= {start} AND {expression} < {end})"));
        }
        if timestamp && operator == CompareOp::NotEq && resolved.day_range {
            let start = self.bind(resolved.value);
            let end = self.bind(resolved.end.expect("day ranges always have an end"));
            return Ok(format!("({expression} < {start} OR {expression} >= {end})"));
        }
        self.simple_compare(expression, operator, resolved.value)
    }

    fn text_compare(&mut self, field: Field, operator: CompareOp, value: &QueryValue) -> AppResult<String> {
        let placeholder = self.bind(self.literal(value)?);
        let contains = match field {
            Field::Summary => format!("INSTR(LOWER(i.summary), LOWER({placeholder})) > 0"),
            Field::Description => format!("INSTR(LOWER(i.description_md), LOWER({placeholder})) > 0"),
            Field::Comment => {
                format!("EXISTS (SELECT 1 FROM comments qc WHERE qc.issue_key = i.key AND INSTR(LOWER(qc.body_md), LOWER({placeholder})) > 0)")
            }
            Field::Text => format!(
                "(INSTR(LOWER(i.summary), LOWER({placeholder})) > 0 OR INSTR(LOWER(i.description_md), LOWER({placeholder})) > 0 OR EXISTS (SELECT 1 FROM comments qc WHERE qc.issue_key = i.key AND INSTR(LOWER(qc.body_md), LOWER({placeholder})) > 0))"
            ),
            _ => unreachable!("text comparison field"),
        };
        Ok(if operator == CompareOp::NotContains {
            format!("NOT ({contains})")
        } else {
            contains
        })
    }

    fn sprint_compare(&mut self, operator: CompareOp, value: &QueryValue) -> AppResult<String> {
        let value = self.literal(value)?;
        let placeholder = self.bind(value);
        let exists = format!(
            "EXISTS (SELECT 1 FROM sprint_issues qsi JOIN sprints qsp ON qsp.id = qsi.sprint_id WHERE qsi.issue_key = CASE WHEN it.hierarchy = -1 THEN i.parent_key ELSE i.key END AND qsi.removed_at IS NULL AND (CAST(qsp.seq AS TEXT) = {placeholder} OR LOWER(qsp.name) = LOWER({placeholder})))"
        );
        Ok(if operator == CompareOp::Eq { exists } else { format!("NOT {exists}") })
    }

    fn sprint_in(&mut self, negated: bool, values: &[QueryValue]) -> AppResult<String> {
        let mut predicates = Vec::new();
        for value in values {
            match value {
                QueryValue::Function { name, .. } => {
                    let state = match name.to_ascii_lowercase().as_str() {
                        "opensprints" => "qsp.state IN ('future', 'active')",
                        "closedsprints" => "qsp.state = 'closed'",
                        "futuresprints" => "qsp.state = 'future'",
                        _ => unreachable!("functions are validated by the parser"),
                    };
                    predicates.push(state.to_owned());
                }
                QueryValue::Literal { text, .. } => {
                    let placeholder = self.bind(text.clone());
                    predicates.push(format!(
                        "(CAST(qsp.seq AS TEXT) = {placeholder} OR LOWER(qsp.name) = LOWER({placeholder}))"
                    ));
                }
            }
        }
        let exists = format!(
            "EXISTS (SELECT 1 FROM sprint_issues qsi JOIN sprints qsp ON qsp.id = qsi.sprint_id WHERE qsi.issue_key = CASE WHEN it.hierarchy = -1 THEN i.parent_key ELSE i.key END AND qsi.removed_at IS NULL AND ({}))",
            predicates.join(" OR ")
        );
        Ok(if negated { format!("NOT {exists}") } else { exists })
    }

    fn literal(&self, value: &QueryValue) -> AppResult<String> {
        match value {
            QueryValue::Literal { text, .. } => Ok(text.clone()),
            QueryValue::Function { .. } => Err(value_error(value, "literal value", "function is not valid for this comparison")),
        }
    }

    fn simple_compare(&mut self, expression: &str, operator: CompareOp, value: impl Into<SqlValue>) -> AppResult<String> {
        let placeholder = self.bind(value);
        Ok(format!("{expression} {} {placeholder}", sql_operator(operator)))
    }

    fn case_insensitive_compare(&mut self, expression: &str, operator: CompareOp, value: String) -> AppResult<String> {
        let placeholder = self.bind(value);
        Ok(format!("LOWER({expression}) {} LOWER({placeholder})", sql_operator(operator)))
    }

    fn bind(&mut self, value: impl Into<SqlValue>) -> String {
        self.params.push(value.into());
        format!("?{}", self.params.len())
    }
}

fn alias_expressions(field: Field) -> (&'static str, &'static str, &'static str) {
    match field {
        Field::Project => ("i.project_key", "project_aliases", "project_key"),
        Field::Key => ("i.key", "issue_key_aliases", "issue_key"),
        Field::Parent => ("i.parent_key", "issue_key_aliases", "issue_key"),
        _ => unreachable!("field does not have key aliases"),
    }
}

fn field_expression(field: Field) -> &'static str {
    match field {
        Field::Project => "i.project_key",
        Field::Key => "i.key",
        Field::IssueType => "i.issue_type",
        Field::Hierarchy => "it.hierarchy",
        Field::Status => "i.status",
        Field::Category => "s.category",
        Field::Priority => "i.priority",
        Field::Parent => "i.parent_key",
        Field::Due => "i.due_date",
        Field::Start => "i.start_date",
        Field::Created => "i.created_at",
        Field::Updated => "i.updated_at",
        Field::Resolved => "i.resolved_at",
        Field::Summary => "i.summary",
        Field::Description => "i.description_md",
        Field::Labels | Field::Sprint | Field::Comment | Field::Text => unreachable!("field requires a specialized expression"),
    }
}

fn sql_operator(operator: CompareOp) -> &'static str {
    match operator {
        CompareOp::Eq => "=",
        CompareOp::NotEq => "!=",
        CompareOp::Greater => ">",
        CompareOp::GreaterEq => ">=",
        CompareOp::Less => "<",
        CompareOp::LessEq => "<=",
        CompareOp::Contains | CompareOp::NotContains => unreachable!("text operators have specialized compilation"),
    }
}

fn normalize_category(value: &str) -> String {
    match value.to_ascii_lowercase().as_str() {
        "done" => "done".to_owned(),
        "to do" | "todo" | "new" => "new".to_owned(),
        "in progress" | "indeterminate" => "indeterminate".to_owned(),
        _ => value.to_ascii_lowercase(),
    }
}

fn parse_key(value: &str) -> Option<(String, i64)> {
    let (project, sequence) = value.rsplit_once('-')?;
    Some((project.to_owned(), sequence.parse().ok()?))
}

struct ResolvedDate {
    value: String,
    end: Option<String>,
    day_range: bool,
}

fn resolve_date_value(value: &QueryValue, now: Timestamp, timestamp: bool) -> AppResult<ResolvedDate> {
    let local_now = crate::time::to_local(now);
    let (date, exact, end_of_day) = match value {
        QueryValue::Function { name, .. } if name.eq_ignore_ascii_case("now") => {
            if timestamp {
                return Ok(ResolvedDate {
                    value: crate::clock::format_timestamp(now),
                    end: None,
                    day_range: false,
                });
            }
            (local_now.date(), false, false)
        }
        QueryValue::Function { name, .. } if name.eq_ignore_ascii_case("startOfDay") => (local_now.date(), true, false),
        QueryValue::Function { name, .. } if name.eq_ignore_ascii_case("endOfDay") => (local_now.date(), true, true),
        QueryValue::Literal { text, .. } => {
            if let Some(date) = relative_date(text, local_now.date())? {
                (date, true, false)
            } else {
                let date =
                    parse_strict_date(text).ok_or_else(|| value_error(value, "YYYY-MM-DD, relative date, or date function", "invalid date value"))?;
                (date, true, false)
            }
        }
        QueryValue::Function { .. } => return Err(value_error(value, "date function", "invalid date function")),
    };
    if !timestamp {
        return Ok(ResolvedDate {
            value: date.to_string(),
            end: None,
            day_range: false,
        });
    }
    let start = local_midnight(date)?;
    if end_of_day {
        let next = crate::time::checked_add_days(date, 1).map_err(|_| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))?;
        let end = local_midnight(next)?
            .checked_sub(SignedDuration::from_millis(1))
            .map_err(|_| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))?;
        return Ok(ResolvedDate {
            value: crate::clock::format_timestamp(end),
            end: None,
            day_range: false,
        });
    }
    let end = if exact {
        let next = crate::time::checked_add_days(date, 1).map_err(|_| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))?;
        Some(crate::clock::format_timestamp(local_midnight(next)?))
    } else {
        None
    };
    Ok(ResolvedDate {
        value: crate::clock::format_timestamp(start),
        end,
        day_range: exact,
    })
}

fn relative_date(value: &str, today: Date) -> AppResult<Option<Date>> {
    let Some((number, multiplier)) = value
        .strip_suffix('d')
        .or_else(|| value.strip_suffix('D'))
        .map(|number| (number, 1))
        .or_else(|| value.strip_suffix('w').or_else(|| value.strip_suffix('W')).map(|number| (number, 7)))
    else {
        return Ok(None);
    };
    let Some(amount) = number.parse::<i64>().ok() else {
        return Ok(None);
    };
    let days = amount
        .checked_mul(multiplier)
        .ok_or_else(|| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))?;
    crate::time::checked_add_days(today, days)
        .map(Some)
        .map_err(|_| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))
}

fn parse_strict_date(value: &str) -> Option<Date> {
    crate::time::parse_date(value)
}

fn local_midnight(date: Date) -> AppResult<Timestamp> {
    crate::time::local_midnight(date).map_err(|_| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))
}

fn compile_order(orders: &[Order]) -> String {
    let mut parts = Vec::new();
    for order in orders {
        let direction = match order.direction {
            Direction::Asc => "ASC",
            Direction::Desc => "DESC",
        };
        match order.field {
            OrderField::Key => {
                parts.push(format!("i.project_key {direction}"));
                parts.push(format!("i.seq {direction}"));
            }
            OrderField::Due => push_null_last(&mut parts, "i.due_date", direction),
            OrderField::Start => push_null_last(&mut parts, "i.start_date", direction),
            OrderField::Created => parts.push(format!("i.created_at {direction}")),
            OrderField::Updated => parts.push(format!("i.updated_at {direction}")),
            OrderField::Resolved => push_null_last(&mut parts, "i.resolved_at", direction),
            OrderField::Priority => {
                parts.push("i.priority IS NULL ASC".to_owned());
                let position_direction = if order.direction == Direction::Desc { "ASC" } else { "DESC" };
                parts.push(format!("pr.position {position_direction}"));
            }
            OrderField::Status => {
                parts.push(format!(
                    "CASE s.category WHEN 'new' THEN 0 WHEN 'indeterminate' THEN 1 WHEN 'done' THEN 2 END {direction}"
                ));
                parts.push(format!("s.position {direction}"));
            }
            OrderField::Summary => parts.push(format!("LOWER(i.summary) {direction}")),
            OrderField::IssueType => parts.push(format!("LOWER(i.issue_type) {direction}")),
        }
    }
    parts.push("i.project_key ASC".to_owned());
    parts.push("i.seq ASC".to_owned());
    parts.join(", ")
}

fn push_null_last(parts: &mut Vec<String>, expression: &str, direction: &str) {
    parts.push(format!("{expression} IS NULL ASC"));
    parts.push(format!("{expression} {direction}"));
}
