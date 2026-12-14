//! Metadata and examples for import formats.

use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang};

use super::record::{FIELD_DEFINITIONS, FieldDefinition, FieldKind};

pub const CSV_EXAMPLE: &str = "\
summary,type,project,ref,parent_ref,start,due,labels\n\
Article series,EPIC,DEMO,series,,2026-12-15,2026-12-31,planning\n\
Draft the first article,TASK,DEMO,,series,2026-12-15,2026-12-20,paper;draft\n\
Review the first article,TASK,DEMO,,series,2026-12-15,2026-12-22,paper;review\n";

pub const JSON_EXAMPLE: &str = r#"{
  "defaults": {
    "project": "DEMO",
    "start": "2026-12-15"
  },
  "issues": [
    {
      "summary": "Article series",
      "type": "EPIC",
      "ref": "series",
      "due": "2026-12-31",
      "labels": ["planning"]
    },
    {
      "summary": "Draft the first article",
      "type": "TASK",
      "parent_ref": "series",
      "due": "2026-12-20",
      "labels": ["paper", "draft"]
    },
    {
      "summary": "Review the first article",
      "type": "TASK",
      "parent_ref": "series",
      "due": "2026-12-22",
      "labels": ["paper", "review"]
    }
  ]
}
"#;

pub const JSONL_EXAMPLE: &str = r#"{"summary":"Article series","type":"EPIC","project":"DEMO","ref":"series","start":"2026-12-15","due":"2026-12-31","labels":["planning"]}
{"summary":"Draft the first article","type":"TASK","project":"DEMO","parent_ref":"series","start":"2026-12-15","due":"2026-12-20","labels":["paper","draft"]}
{"summary":"Review the first article","type":"TASK","project":"DEMO","parent_ref":"series","start":"2026-12-15","due":"2026-12-22","labels":["paper","review"]}
"#;

pub const TOML_EXAMPLE: &str = r#"[defaults]
project = "DEMO"
start = 2026-12-15

[[issue]]
summary = "Article series"
type = "EPIC"
ref = "series"
due = 2026-12-31
labels = ["planning"]

[[issue]]
summary = "Draft the first article"
type = "TASK"
parent_ref = "series"
due = 2026-12-20
labels = ["paper", "draft"]

[[issue]]
summary = "Review the first article"
type = "TASK"
parent_ref = "series"
due = 2026-12-22
labels = ["paper", "review"]
"#;

pub const YAML_EXAMPLE: &str = r#"defaults:
  project: DEMO
  start: 2026-12-15
issues:
  - summary: Article series
    type: EPIC
    ref: series
    due: 2026-12-31
    labels: [planning]
  - summary: Draft the first article
    type: TASK
    parent_ref: series
    due: 2026-12-20
    labels: [paper, draft]
  - summary: Review the first article
    type: TASK
    parent_ref: series
    due: 2026-12-22
    labels: [paper, review]
"#;

#[derive(Clone, Copy)]
struct FormatDefinition {
    name: &'static str,
    extensions: &'static [&'static str],
    defaults: bool,
    example: &'static str,
}

const FORMAT_DEFINITIONS: &[FormatDefinition] = &[
    FormatDefinition {
        name: "csv",
        extensions: &[".csv"],
        defaults: false,
        example: CSV_EXAMPLE,
    },
    FormatDefinition {
        name: "json",
        extensions: &[".json"],
        defaults: true,
        example: JSON_EXAMPLE,
    },
    FormatDefinition {
        name: "jsonl",
        extensions: &[".jsonl"],
        defaults: false,
        example: JSONL_EXAMPLE,
    },
    FormatDefinition {
        name: "toml",
        extensions: &[".toml"],
        defaults: true,
        example: TOML_EXAMPLE,
    },
    FormatDefinition {
        name: "yaml",
        extensions: &[".yaml", ".yml"],
        defaults: true,
        example: YAML_EXAMPLE,
    },
];

#[derive(Serialize)]
struct FormatSummary {
    name: &'static str,
    extensions: &'static [&'static str],
    defaults: bool,
}

#[derive(Serialize)]
struct FormatsOutput {
    schema: &'static str,
    formats: Vec<FormatSummary>,
}

#[derive(Serialize)]
struct FieldOutput {
    name: &'static str,
    #[serde(rename = "type")]
    field_type: &'static str,
    required: bool,
    description: &'static str,
}

#[derive(Serialize)]
struct FormatOutput {
    schema: &'static str,
    name: &'static str,
    extensions: &'static [&'static str],
    defaults: bool,
    fields: Vec<FieldOutput>,
    default_keys: Vec<&'static str>,
    example: &'static str,
}

pub fn render(requested: Option<&str>, json: bool, lang: Lang) -> AppResult<String> {
    match requested {
        None => render_list(json, lang),
        Some(requested) => {
            let definition = find(requested).ok_or_else(|| AppError::Invalid(i18n::unsupported_import_format(lang, requested)))?;
            render_details(definition, json, lang)
        }
    }
}

fn find(requested: &str) -> Option<&'static FormatDefinition> {
    let requested = requested.to_ascii_lowercase();
    let requested = if requested == "yml" { "yaml" } else { requested.as_str() };
    FORMAT_DEFINITIONS.iter().find(|definition| definition.name == requested)
}

fn render_list(json: bool, lang: Lang) -> AppResult<String> {
    if json {
        return crate::output::json_line(&FormatsOutput {
            schema: "rs-tickets.import-formats/v1",
            formats: FORMAT_DEFINITIONS
                .iter()
                .map(|definition| FormatSummary {
                    name: definition.name,
                    extensions: definition.extensions,
                    defaults: definition.defaults,
                })
                .collect(),
        });
    }
    let labels = i18n::import_formats_labels(lang);
    let mut lines = vec![labels.list_heading.to_owned()];
    let mut rows = vec![vec![labels.name.to_owned(), labels.extensions.to_owned(), labels.defaults.to_owned()]];
    rows.extend(FORMAT_DEFINITIONS.iter().map(|definition| {
        vec![
            definition.name.to_owned(),
            definition.extensions.join(", "),
            if definition.defaults {
                labels.defaults_yes.to_owned()
            } else {
                labels.defaults_no.to_owned()
            },
        ]
    }));
    lines.extend(crate::text::format_table(&rows));
    lines.push(labels.details_hint.to_owned());
    Ok(lines.join("\n"))
}

fn render_details(definition: &FormatDefinition, json: bool, lang: Lang) -> AppResult<String> {
    let fields = FIELD_DEFINITIONS
        .iter()
        .map(|field| field_output(field, lang))
        .collect::<AppResult<Vec<_>>>()?;
    let default_keys = if definition.defaults {
        FIELD_DEFINITIONS
            .iter()
            .filter(|field| field.allowed_in_defaults)
            .map(|field| field.name)
            .collect()
    } else {
        Vec::new()
    };
    if json {
        return crate::output::json_line(&FormatOutput {
            schema: "rs-tickets.import-formats/v1",
            name: definition.name,
            extensions: definition.extensions,
            defaults: definition.defaults,
            fields,
            default_keys,
            example: definition.example,
        });
    }

    let labels = i18n::import_formats_labels(lang);
    let mut lines = vec![
        heading_value(lang, labels.format_heading, definition.name),
        heading_value(lang, labels.extensions, &definition.extensions.join(", ")),
        heading_value(
            lang,
            labels.defaults,
            if definition.defaults {
                labels.defaults_yes
            } else {
                labels.defaults_no_detail
            },
        ),
        labels.fields.to_owned(),
    ];
    let mut rows = vec![vec![
        labels.field_name.to_owned(),
        labels.field_type.to_owned(),
        labels.required.to_owned(),
        labels.description.to_owned(),
    ]];
    rows.extend(fields.iter().map(|field| {
        vec![
            field.name.to_owned(),
            field.field_type.to_owned(),
            if field.required { labels.yes.to_owned() } else { labels.no.to_owned() },
            field.description.to_owned(),
        ]
    }));
    lines.extend(crate::text::format_table(&rows));
    if definition.defaults {
        lines.push(heading_value(lang, labels.default_keys, &default_keys.join(", ")));
    } else {
        lines.push(labels.no_defaults.to_owned());
    }
    lines.push(heading_value(lang, labels.precedence, labels.precedence_value));
    lines.push(heading_value(
        lang,
        labels.notes,
        i18n::import_format_note(lang, definition.name)
            .ok_or_else(|| AppError::Internal(format!("missing import-format note for {}", definition.name)))?,
    ));
    lines.push(labels.example.to_owned());
    lines.push(definition.example.trim_end().to_owned());
    Ok(lines.join("\n"))
}

fn field_output(field: &FieldDefinition, lang: Lang) -> AppResult<FieldOutput> {
    Ok(FieldOutput {
        name: field.name,
        field_type: field_type(field.kind),
        required: field.required,
        description: i18n::import_field_description(lang, field.name)
            .ok_or_else(|| AppError::Internal(format!("missing import-field description for {}", field.name)))?,
    })
}

fn field_type(kind: FieldKind) -> &'static str {
    match kind {
        FieldKind::String => "string",
        FieldKind::Number => "number",
        FieldKind::Strings => "array of strings",
    }
}

fn heading_value(lang: Lang, heading: &str, value: &str) -> String {
    match lang {
        Lang::En => format!("{heading}: {value}"),
        Lang::Ja => format!("{heading}：{value}"),
    }
}
