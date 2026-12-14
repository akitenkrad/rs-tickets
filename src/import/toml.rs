use serde_json::{Map, Number, Value};

use super::json::{parse_record, parse_values, problem};
use super::record::{ImportProblem, LocatedRecord, ParsedFile, Position, RawValues};

const TIME_BEARING_DATE_MESSAGE: &str = "TOML date-times and times are not supported; use a YYYY-MM-DD date";

pub fn parse(text: &str) -> crate::error::AppResult<ParsedFile> {
    let mut problems = Vec::new();
    let mut root = match text.parse::<toml::Table>() {
        Ok(root) => root,
        Err(error) => {
            problem(&mut problems, Position::Named("input".to_owned()), "", format!("invalid TOML: {error}"));
            return Ok(ParsedFile {
                problems,
                ..ParsedFile::default()
            });
        }
    };

    for name in root.keys().filter(|name| name.as_str() != "defaults" && name.as_str() != "issue") {
        problem(&mut problems, Position::Named("input".to_owned()), name, "unknown field");
    }

    let defaults = match root.remove("defaults") {
        None => RawValues::default(),
        Some(toml::Value::Table(values)) => {
            let position = Position::Named("defaults".to_owned());
            let values = table_to_json(values, &position, &mut problems);
            parse_values(&values, position, true, &mut problems)
        }
        Some(_) => {
            problem(&mut problems, Position::Named("defaults".to_owned()), "", "must be a table");
            RawValues::default()
        }
    };

    let records = match root.remove("issue") {
        Some(toml::Value::Array(issues)) => parse_issues(issues, &mut problems),
        Some(_) => {
            problem(&mut problems, Position::Named("input".to_owned()), "issue", "must be an array of tables");
            Vec::new()
        }
        None => {
            problem(&mut problems, Position::Named("input".to_owned()), "issue", "is required");
            Vec::new()
        }
    };

    Ok(ParsedFile { defaults, records, problems })
}

fn parse_issues(issues: Vec<toml::Value>, problems: &mut Vec<ImportProblem>) -> Vec<LocatedRecord> {
    issues
        .into_iter()
        .enumerate()
        .filter_map(|(index, issue)| {
            let position = Position::Index(index);
            match issue {
                toml::Value::Table(values) => {
                    let values = table_to_json(values, &position, problems);
                    Some(LocatedRecord {
                        position: position.clone(),
                        record: parse_record(&values, position, problems),
                    })
                }
                _ => {
                    problem(problems, position, "", "issue must be a table");
                    None
                }
            }
        })
        .collect()
}

fn table_to_json(table: toml::Table, position: &Position, problems: &mut Vec<ImportProblem>) -> Map<String, Value> {
    table
        .into_iter()
        .map(|(name, value)| {
            let value = if matches!(name.as_str(), "start" | "due") {
                date_value_to_json(value, &name, position, problems)
            } else {
                value_to_json(value)
            };
            (name, value)
        })
        .collect()
}

fn date_value_to_json(value: toml::Value, field: &str, position: &Position, problems: &mut Vec<ImportProblem>) -> Value {
    match value {
        toml::Value::Datetime(value) if value.date.is_some() && value.time.is_none() && value.offset.is_none() => Value::String(value.to_string()),
        toml::Value::Datetime(_) => {
            problem(problems, position.clone(), field, TIME_BEARING_DATE_MESSAGE);
            Value::Null
        }
        value => value_to_json(value),
    }
}

fn value_to_json(value: toml::Value) -> Value {
    match value {
        toml::Value::String(value) => Value::String(value),
        toml::Value::Integer(value) => Value::Number(value.into()),
        toml::Value::Float(value) => Number::from_f64(value)
            .map(Value::Number)
            .unwrap_or_else(|| Value::String(value.to_string())),
        toml::Value::Boolean(value) => Value::Bool(value),
        toml::Value::Datetime(value) => {
            let mut invalid = Map::new();
            invalid.insert("datetime".to_owned(), Value::String(value.to_string()));
            Value::Object(invalid)
        }
        toml::Value::Array(values) => Value::Array(values.into_iter().map(value_to_json).collect()),
        toml::Value::Table(values) => Value::Object(values.into_iter().map(|(name, value)| (name, value_to_json(value))).collect()),
    }
}
