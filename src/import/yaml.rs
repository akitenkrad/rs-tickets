use saphyr::{LoadableYamlNode, Scalar, Yaml};
use serde_json::{Map, Number, Value};

use super::json::{parse_value, problem};
use super::record::{ParsedFile, Position};

pub fn parse(text: &str) -> crate::error::AppResult<ParsedFile> {
    let mut problems = Vec::new();
    let documents = match Yaml::load_from_str(text) {
        Ok(documents) => documents,
        Err(error) => {
            problem(&mut problems, Position::Named("input".to_owned()), "", format!("invalid YAML: {error}"));
            return Ok(ParsedFile {
                problems,
                ..ParsedFile::default()
            });
        }
    };
    if documents.len() != 1 {
        problem(
            &mut problems,
            Position::Named("input".to_owned()),
            "",
            "YAML input must contain exactly one document",
        );
        return Ok(ParsedFile {
            problems,
            ..ParsedFile::default()
        });
    }
    let Some(document) = documents.first() else {
        unreachable!("document count was checked above")
    };
    let value = match yaml_to_json(document) {
        Ok(value) => value,
        Err(message) => {
            problem(&mut problems, Position::Named("input".to_owned()), "", message);
            return Ok(ParsedFile {
                problems,
                ..ParsedFile::default()
            });
        }
    };
    let mut parsed = parse_value(value, &mut problems);
    parsed.problems = problems;
    Ok(parsed)
}

fn yaml_to_json(yaml: &Yaml<'_>) -> Result<Value, String> {
    match yaml {
        Yaml::Value(Scalar::Null) => Ok(Value::Null),
        Yaml::Value(Scalar::Boolean(value)) => Ok(Value::Bool(*value)),
        Yaml::Value(Scalar::Integer(value)) => Ok(Value::Number((*value).into())),
        Yaml::Value(Scalar::FloatingPoint(value)) => Number::from_f64(value.into_inner())
            .map(Value::Number)
            .ok_or_else(|| "YAML floating-point value is outside the supported range".to_owned()),
        Yaml::Value(Scalar::String(value)) => Ok(Value::String(value.to_string())),
        Yaml::Sequence(values) => values.iter().map(yaml_to_json).collect::<Result<Vec<_>, _>>().map(Value::Array),
        Yaml::Mapping(values) => {
            let mut result = Map::new();
            for (key, value) in values {
                let Some(key) = key.as_str() else {
                    return Err("YAML mapping keys must be strings".to_owned());
                };
                result.insert(key.to_owned(), yaml_to_json(value)?);
            }
            Ok(Value::Object(result))
        }
        Yaml::Tagged(_, value) => yaml_to_json(value),
        Yaml::Representation(value, _, _) => Ok(Value::String(value.to_string())),
        Yaml::Alias(_) => Err("unresolved YAML alias".to_owned()),
        Yaml::BadValue => Err("invalid YAML value".to_owned()),
    }
}
