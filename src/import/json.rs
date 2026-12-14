use serde_json::{Map, Value};

use crate::error::AppResult;

use super::Format;
use super::record::{ImportProblem, LocatedRecord, ParsedFile, Position, RawRecord, RawValues, field_definition};

pub fn parse(text: &str, format: Format) -> AppResult<ParsedFile> {
    let mut problems = Vec::new();
    let mut parsed = match format {
        Format::Csv => unreachable!("CSV is parsed by the CSV parser"),
        Format::Json => parse_json(text, &mut problems),
        Format::Jsonl => parse_jsonl(text, &mut problems),
        Format::Toml => unreachable!("TOML is parsed by the TOML parser"),
        Format::Yaml => unreachable!("YAML is parsed by the YAML parser"),
    };
    parsed.problems = problems;
    Ok(parsed)
}

fn parse_json(text: &str, problems: &mut Vec<ImportProblem>) -> ParsedFile {
    let value = match serde_json::from_str::<Value>(text) {
        Ok(value) => value,
        Err(error) => {
            problem(problems, Position::Named("input".to_owned()), "", format!("invalid JSON: {error}"));
            return ParsedFile::default();
        }
    };
    parse_value(value, problems)
}

pub(crate) fn parse_value(value: Value, problems: &mut Vec<ImportProblem>) -> ParsedFile {
    match value {
        Value::Array(issues) => ParsedFile {
            records: parse_records(issues, false, problems),
            ..ParsedFile::default()
        },
        Value::Object(mut root) => {
            for name in root.keys().filter(|name| name.as_str() != "defaults" && name.as_str() != "issues") {
                problem(problems, Position::Named("input".to_owned()), name, "unknown field");
            }
            let defaults = match root.remove("defaults") {
                None => RawValues::default(),
                Some(Value::Object(values)) => parse_values(&values, Position::Named("defaults".to_owned()), true, problems),
                Some(_) => {
                    problem(problems, Position::Named("defaults".to_owned()), "", "must be an object");
                    RawValues::default()
                }
            };
            let records = match root.remove("issues") {
                Some(Value::Array(issues)) => parse_records(issues, false, problems),
                Some(_) => {
                    problem(problems, Position::Named("input".to_owned()), "issues", "must be an array");
                    Vec::new()
                }
                None => {
                    problem(problems, Position::Named("input".to_owned()), "issues", "is required");
                    Vec::new()
                }
            };
            ParsedFile {
                defaults,
                records,
                ..ParsedFile::default()
            }
        }
        _ => {
            problem(
                problems,
                Position::Named("input".to_owned()),
                "",
                "JSON input must be an array or an object",
            );
            ParsedFile::default()
        }
    }
}

fn parse_jsonl(text: &str, problems: &mut Vec<ImportProblem>) -> ParsedFile {
    let mut records = Vec::new();
    for (offset, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let position = Position::Line(offset + 1);
        match serde_json::from_str::<Value>(line) {
            Ok(Value::Object(values)) => records.push(LocatedRecord {
                position: position.clone(),
                record: parse_record(&values, position, problems),
            }),
            Ok(_) => problem(problems, position, "", "JSONL line must be an object"),
            Err(error) => problem(problems, position, "", format!("invalid JSON: {error}")),
        }
    }
    ParsedFile {
        records,
        ..ParsedFile::default()
    }
}

fn parse_records(values: Vec<Value>, jsonl: bool, problems: &mut Vec<ImportProblem>) -> Vec<LocatedRecord> {
    values
        .into_iter()
        .enumerate()
        .filter_map(|(index, value)| {
            let position = Position::Index(if jsonl { index + 1 } else { index });
            match value {
                Value::Object(values) => Some(LocatedRecord {
                    position: position.clone(),
                    record: parse_record(&values, position, problems),
                }),
                _ => {
                    problem(problems, position, "", "issue must be an object");
                    None
                }
            }
        })
        .collect()
}

pub(crate) fn parse_record(values: &Map<String, Value>, position: Position, problems: &mut Vec<ImportProblem>) -> RawRecord {
    let common = parse_values(values, position.clone(), false, problems);
    RawRecord {
        summary: string(values, "summary", &position, problems),
        values: common,
        reference: string(values, "ref", &position, problems),
        parent_ref: string(values, "parent_ref", &position, problems),
    }
}

pub(crate) fn parse_values(values: &Map<String, Value>, position: Position, defaults: bool, problems: &mut Vec<ImportProblem>) -> RawValues {
    for name in values.keys() {
        match field_definition(name) {
            None => problem(problems, position.clone(), name, "unknown field"),
            Some(field) if defaults && !field.allowed_in_defaults => problem(problems, position.clone(), name, "field is not allowed in defaults"),
            Some(_) => {}
        }
    }
    RawValues {
        issue_type: string(values, "type", &position, problems),
        project: string(values, "project", &position, problems),
        parent: string(values, "parent", &position, problems),
        priority: string(values, "priority", &position, problems),
        start: string(values, "start", &position, problems),
        due: string(values, "due", &position, problems),
        points: number(values, "points", &position, problems),
        labels: strings(values, "labels", &position, problems),
        description: string(values, "description", &position, problems),
    }
}

fn string(values: &Map<String, Value>, field: &str, position: &Position, problems: &mut Vec<ImportProblem>) -> Option<String> {
    match values.get(field) {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) => Some(value.clone()),
        Some(_) => {
            problem(problems, position.clone(), field, type_message(field));
            None
        }
    }
}

fn number(values: &Map<String, Value>, field: &str, position: &Position, problems: &mut Vec<ImportProblem>) -> Option<f64> {
    match values.get(field) {
        None | Some(Value::Null) => None,
        Some(Value::Number(value)) => value.as_f64().or_else(|| {
            problem(problems, position.clone(), field, "number is outside the supported range");
            None
        }),
        Some(_) => {
            problem(problems, position.clone(), field, type_message(field));
            None
        }
    }
}

fn strings(values: &Map<String, Value>, field: &str, position: &Position, problems: &mut Vec<ImportProblem>) -> Option<Vec<String>> {
    match values.get(field) {
        None | Some(Value::Null) => None,
        Some(Value::Array(values)) => {
            let mut result = Vec::new();
            for value in values {
                match value {
                    Value::String(value) => result.push(value.clone()),
                    _ => problem(problems, position.clone(), field, type_message(field)),
                }
            }
            Some(result)
        }
        Some(_) => {
            problem(problems, position.clone(), field, type_message(field));
            None
        }
    }
}

pub(crate) fn problem(problems: &mut Vec<ImportProblem>, position: Position, field: impl Into<String>, message: impl Into<String>) {
    problems.push(ImportProblem {
        position,
        field: field.into(),
        message: message.into(),
    });
}

fn type_message(field: &str) -> &'static str {
    field_definition(field).map_or("has an invalid type", |definition| definition.kind.type_message())
}
