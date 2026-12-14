use std::collections::HashSet;

use serde_json::{Map, Number, Value};

use super::json::{parse_record, problem};
use super::record::{LocatedRecord, ParsedFile, Position, field_definition};

pub fn parse(text: &str) -> crate::error::AppResult<ParsedFile> {
    let mut problems = Vec::new();
    let mut reader = csv::ReaderBuilder::new().flexible(true).from_reader(text.as_bytes());
    let headers = match reader.headers() {
        Ok(headers) => headers.iter().map(str::trim).map(str::to_owned).collect::<Vec<_>>(),
        Err(error) => {
            problem(&mut problems, Position::Named("input".to_owned()), "", format!("invalid CSV: {error}"));
            return Ok(ParsedFile {
                problems,
                ..ParsedFile::default()
            });
        }
    };
    if headers.is_empty() {
        problem(&mut problems, Position::Line(1), "", "CSV header row is required");
    }
    let mut seen = HashSet::new();
    for header in &headers {
        if field_definition(header).is_none() {
            problem(&mut problems, Position::Line(1), header, "unknown field");
        }
        if !seen.insert(header.clone()) {
            problem(&mut problems, Position::Line(1), header, "duplicate field");
        }
    }

    let mut records = Vec::new();
    for result in reader.records() {
        let record = match result {
            Ok(record) => record,
            Err(error) => {
                let line = error.position().map_or(1, csv::Position::line) as usize;
                problem(&mut problems, Position::Line(line), "", format!("invalid CSV: {error}"));
                continue;
            }
        };
        let position = Position::Line(record.position().map_or(1, csv::Position::line) as usize);
        if record.len() != headers.len() {
            problem(
                &mut problems,
                position.clone(),
                "",
                format!("expected {} columns, found {}", headers.len(), record.len()),
            );
        }
        let mut values = Map::new();
        for (header, cell) in headers.iter().zip(record.iter()) {
            if cell.is_empty() || field_definition(header).is_none() {
                continue;
            }
            let value = match header.as_str() {
                "labels" => Value::Array(
                    cell.split(';')
                        .map(str::trim)
                        .filter(|label| !label.is_empty())
                        .map(|label| Value::String(label.to_owned()))
                        .collect(),
                ),
                "points" => cell
                    .parse::<f64>()
                    .ok()
                    .and_then(Number::from_f64)
                    .map_or_else(|| Value::String(cell.to_owned()), Value::Number),
                _ => Value::String(cell.to_owned()),
            };
            values.insert(header.clone(), value);
        }
        records.push(LocatedRecord {
            position: position.clone(),
            record: parse_record(&values, position, &mut problems),
        });
    }

    Ok(ParsedFile {
        records,
        problems,
        ..ParsedFile::default()
    })
}
