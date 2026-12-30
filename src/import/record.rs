use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FieldKind {
    String,
    Number,
    Strings,
}

#[derive(Clone, Copy, Debug)]
pub struct FieldDefinition {
    pub name: &'static str,
    pub kind: FieldKind,
    pub required: bool,
    pub allowed_in_defaults: bool,
}

pub const FIELD_DEFINITIONS: &[FieldDefinition] = &[
    FieldDefinition {
        name: "summary",
        kind: FieldKind::String,
        required: true,
        allowed_in_defaults: false,
    },
    FieldDefinition {
        name: "type",
        kind: FieldKind::String,
        required: false,
        allowed_in_defaults: true,
    },
    FieldDefinition {
        name: "project",
        kind: FieldKind::String,
        required: false,
        allowed_in_defaults: true,
    },
    FieldDefinition {
        name: "parent",
        kind: FieldKind::String,
        required: false,
        allowed_in_defaults: true,
    },
    FieldDefinition {
        name: "ref",
        kind: FieldKind::String,
        required: false,
        allowed_in_defaults: false,
    },
    FieldDefinition {
        name: "parent_ref",
        kind: FieldKind::String,
        required: false,
        allowed_in_defaults: false,
    },
    FieldDefinition {
        name: "priority",
        kind: FieldKind::String,
        required: false,
        allowed_in_defaults: true,
    },
    FieldDefinition {
        name: "start",
        kind: FieldKind::String,
        required: false,
        allowed_in_defaults: true,
    },
    FieldDefinition {
        name: "due",
        kind: FieldKind::String,
        required: false,
        allowed_in_defaults: true,
    },
    FieldDefinition {
        name: "points",
        kind: FieldKind::Number,
        required: false,
        allowed_in_defaults: true,
    },
    FieldDefinition {
        name: "labels",
        kind: FieldKind::Strings,
        required: false,
        allowed_in_defaults: true,
    },
    FieldDefinition {
        name: "description",
        kind: FieldKind::String,
        required: false,
        allowed_in_defaults: true,
    },
];

pub fn field_definition(name: &str) -> Option<&'static FieldDefinition> {
    FIELD_DEFINITIONS.iter().find(|field| field.name == name)
}

impl FieldKind {
    pub fn type_message(self) -> &'static str {
        match self {
            Self::String => "must be a string",
            Self::Number => "must be a number",
            Self::Strings => "must be an array of strings",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Position {
    Line(usize),
    Index(usize),
    Named(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ImportProblem {
    pub position: Position,
    pub field: String,
    pub message: String,
}

#[derive(Clone, Debug, Default)]
pub struct RawValues {
    pub issue_type: Option<String>,
    pub project: Option<String>,
    pub parent: Option<String>,
    pub priority: Option<String>,
    pub start: Option<String>,
    pub due: Option<String>,
    pub points: Option<f64>,
    pub labels: Option<Vec<String>>,
    pub description: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct RawRecord {
    pub summary: Option<String>,
    pub values: RawValues,
    pub reference: Option<String>,
    pub parent_ref: Option<String>,
}

#[derive(Clone, Debug)]
pub struct LocatedRecord {
    pub position: Position,
    pub record: RawRecord,
}

#[derive(Clone, Debug, Default)]
pub struct ParsedFile {
    pub defaults: RawValues,
    pub records: Vec<LocatedRecord>,
    pub problems: Vec<ImportProblem>,
}

#[derive(Clone, Debug, Default)]
pub struct CommandDefaults {
    pub project: Option<String>,
    pub parent: Option<String>,
    pub issue_type: Option<String>,
    pub due: Option<String>,
    pub start: Option<String>,
    pub priority: Option<String>,
    pub points: Option<f64>,
    pub description: Option<String>,
    pub labels: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ImportFileReport {
    pub schema: &'static str,
    pub source: String,
    pub format: &'static str,
    pub dry_run: bool,
    pub created: Vec<ImportedIssue>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ImportedIssue {
    pub key: String,
    pub summary: String,
    #[serde(rename = "type")]
    pub issue_type: String,
    pub parent: Option<String>,
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_points: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ImportInboxReport {
    pub schema: &'static str,
    pub store: String,
    pub dry_run: bool,
    pub files: Vec<InboxFileReport>,
    pub ignored: Vec<IgnoredInboxFile>,
}

impl ImportInboxReport {
    pub fn failed(&self) -> bool {
        self.files
            .iter()
            .any(|file| matches!(file.status.as_str(), "invalid" | "failed_after_claim" | "push_failed"))
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct InboxFileReport {
    pub path: String,
    pub format: &'static str,
    pub status: String,
    pub created: Vec<ImportedIssue>,
    pub problems: Vec<ImportProblem>,
    pub archive: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct IgnoredInboxFile {
    pub path: String,
    pub reason: String,
}
