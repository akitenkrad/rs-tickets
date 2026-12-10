use std::collections::{BTreeMap, BTreeSet};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use super::{EntityUid, Hlc, OpId, ReplicaId};

pub const OP_FORMAT_VERSION: u64 = 1;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct CommandHeader {
    pub kind: String,
    pub summary: String,
    pub n: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undoes: Option<OpId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Operation {
    IssueCreate {
        project: String,
        seq: u64,
        fields: BTreeMap<String, Value>,
    },
    IssueSet {
        fields: BTreeMap<String, Value>,
    },
    IssueRekey {
        seq: u64,
    },
    LabelAdd {
        label: String,
    },
    LabelRemove {
        label: String,
        tags: BTreeSet<OpId>,
    },
    CommentAdd {
        issue: EntityUid,
        body: String,
        /// Where the comment came from (`jira` for an imported one); absent for a local comment.
        /// Fixed when the comment is created, not a last-writer-wins field.
        source: Option<String>,
        /// Identifier of the comment in the system it was imported from; fixed at creation.
        external_id: Option<String>,
    },
    CommentEdit {
        body: String,
    },
    CommentDelete,
    LinkAdd {
        link_type: String,
        link: EntityUid,
        /// Identifier of the link in the system it was imported from. The `links` row takes the
        /// value of its earliest add (the add that also gives its uid).
        external_id: Option<String>,
    },
    LinkRemove {
        link_type: String,
        link: EntityUid,
        tags: BTreeSet<OpId>,
    },
    SprintCreate {
        project: String,
        seq: u64,
        fields: BTreeMap<String, Value>,
        /// Identifier of the sprint in the system it was imported from; fixed at creation, not a
        /// last-writer-wins field.
        external_id: Option<String>,
    },
    SprintSet {
        fields: BTreeMap<String, Value>,
    },
    /// The sprint number given anew to a sprint that lost its number to another (05 §6.2), issued
    /// only by the replica that created the sprint.
    SprintRekey {
        seq: u64,
    },
    SprintDelete,
    SprintMemberAdd {
        issue: EntityUid,
    },
    SprintMemberRemove {
        issue: EntityUid,
        tags: BTreeSet<OpId>,
        retract: bool,
    },
    ViewPut {
        definition: Value,
    },
    ViewDelete,
    RecurPut {
        definition: Value,
    },
    RecurDelete,
    RecurOccur {
        date: String,
        issue: EntityUid,
        /// Ordinal of the occurrence in the rule's schedule (`{n}` of the templates), as computed by
        /// the replica that generated the issue.
        seq: Option<u64>,
    },
    ProjectSet {
        fields: BTreeMap<String, Value>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Op {
    pub id: OpId,
    pub hlc: Hlc,
    pub action: Operation,
    pub target: EntityUid,
    pub group: OpId,
    pub actor: String,
    pub replica: ReplicaId,
    pub cmd: Option<CommandHeader>,
}

#[derive(Debug, Error)]
pub enum OpError {
    #[error("invalid operation JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported operation version {0}")]
    UnsupportedVersion(u64),
    #[error("unknown operation type {0}")]
    UnknownOp(String),
    #[error("invalid data for {op}: {message}")]
    InvalidData { op: String, message: String },
}

#[derive(Serialize)]
struct WireOpRef<'a> {
    v: u64,
    id: OpId,
    hlc: Hlc,
    #[serde(rename = "op")]
    kind: &'a str,
    target: EntityUid,
    data: BTreeMap<String, Value>,
    group: OpId,
    actor: &'a str,
    replica: ReplicaId,
    #[serde(skip_serializing_if = "Option::is_none")]
    cmd: Option<&'a CommandHeader>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireOp {
    v: u64,
    id: OpId,
    hlc: Hlc,
    #[serde(rename = "op")]
    kind: String,
    target: EntityUid,
    data: BTreeMap<String, Value>,
    group: OpId,
    actor: String,
    replica: ReplicaId,
    #[serde(default)]
    cmd: Option<CommandHeader>,
}

impl Op {
    pub fn to_json_line(&self) -> String {
        let (kind, data) = self.action.to_wire();
        let wire = WireOpRef {
            v: OP_FORMAT_VERSION,
            id: self.id,
            hlc: self.hlc,
            kind,
            target: self.target,
            data,
            group: self.group,
            actor: &self.actor,
            replica: self.replica,
            cmd: self.cmd.as_ref(),
        };
        let mut line = serde_json::to_string(&wire).expect("operation values are JSON serializable");
        line.push('\n');
        line
    }

    pub fn from_json_line(line: &str) -> Result<Self, OpError> {
        let wire: WireOp = serde_json::from_str(line)?;
        if wire.v != OP_FORMAT_VERSION {
            return Err(OpError::UnsupportedVersion(wire.v));
        }
        let action = Operation::from_wire(&wire.kind, wire.data)?;
        Ok(Self {
            id: wire.id,
            hlc: wire.hlc,
            action,
            target: wire.target,
            group: wire.group,
            actor: wire.actor,
            replica: wire.replica,
            cmd: wire.cmd,
        })
    }
}

impl Operation {
    fn to_wire(&self) -> (&'static str, BTreeMap<String, Value>) {
        let mut data = BTreeMap::new();
        let kind = match self {
            Self::IssueCreate { project, seq, fields } => {
                data.clone_from(fields);
                insert(&mut data, "project", project);
                insert(&mut data, "seq", seq);
                "issue.create"
            }
            Self::IssueSet { fields } => {
                data.clone_from(fields);
                "issue.set"
            }
            Self::IssueRekey { seq } => {
                insert(&mut data, "seq", seq);
                "issue.rekey"
            }
            Self::LabelAdd { label } => {
                insert(&mut data, "label", label);
                "label.add"
            }
            Self::LabelRemove { label, tags } => {
                insert(&mut data, "label", label);
                insert(&mut data, "tags", tags);
                "label.remove"
            }
            Self::CommentAdd {
                issue,
                body,
                source,
                external_id,
            } => {
                insert(&mut data, "body", body);
                insert(&mut data, "issue", issue);
                if let Some(source) = source {
                    insert(&mut data, "source", source);
                }
                if let Some(external_id) = external_id {
                    insert(&mut data, "external_id", external_id);
                }
                "comment.add"
            }
            Self::CommentEdit { body } => {
                insert(&mut data, "body", body);
                "comment.edit"
            }
            Self::CommentDelete => "comment.delete",
            Self::LinkAdd {
                link_type,
                link,
                external_id,
            } => {
                insert(&mut data, "link", link);
                insert(&mut data, "link_type", link_type);
                if let Some(external_id) = external_id {
                    insert(&mut data, "external_id", external_id);
                }
                "link.add"
            }
            Self::LinkRemove { link_type, link, tags } => {
                insert(&mut data, "link", link);
                insert(&mut data, "link_type", link_type);
                insert(&mut data, "tags", tags);
                "link.remove"
            }
            Self::SprintCreate {
                project,
                seq,
                fields,
                external_id,
            } => {
                data.clone_from(fields);
                insert(&mut data, "project", project);
                insert(&mut data, "seq", seq);
                if let Some(external_id) = external_id {
                    insert(&mut data, "external_id", external_id);
                }
                "sprint.create"
            }
            Self::SprintSet { fields } => {
                data.clone_from(fields);
                "sprint.set"
            }
            Self::SprintRekey { seq } => {
                insert(&mut data, "seq", seq);
                "sprint.rekey"
            }
            Self::SprintDelete => "sprint.delete",
            Self::SprintMemberAdd { issue } => {
                insert(&mut data, "issue", issue);
                "sprint.member.add"
            }
            Self::SprintMemberRemove { issue, tags, retract } => {
                insert(&mut data, "issue", issue);
                insert(&mut data, "tags", tags);
                if *retract {
                    insert(&mut data, "retract", retract);
                }
                "sprint.member.remove"
            }
            Self::ViewPut { definition } => {
                insert(&mut data, "definition", definition);
                "view.put"
            }
            Self::ViewDelete => "view.delete",
            Self::RecurPut { definition } => {
                insert(&mut data, "definition", definition);
                "recur.put"
            }
            Self::RecurDelete => "recur.delete",
            Self::RecurOccur { date, issue, seq } => {
                insert(&mut data, "date", date);
                insert(&mut data, "issue", issue);
                if let Some(seq) = seq {
                    insert(&mut data, "seq", seq);
                }
                "recur.occur"
            }
            Self::ProjectSet { fields } => {
                data.clone_from(fields);
                "project.set"
            }
        };
        (kind, data)
    }

    fn from_wire(kind: &str, mut data: BTreeMap<String, Value>) -> Result<Self, OpError> {
        let operation = match kind {
            "issue.create" => Self::IssueCreate {
                project: take(kind, &mut data, "project")?,
                seq: take(kind, &mut data, "seq")?,
                fields: std::mem::take(&mut data),
            },
            "issue.set" => Self::IssueSet {
                fields: std::mem::take(&mut data),
            },
            "issue.rekey" => Self::IssueRekey {
                seq: take(kind, &mut data, "seq")?,
            },
            "label.add" => Self::LabelAdd {
                label: take(kind, &mut data, "label")?,
            },
            "label.remove" => Self::LabelRemove {
                label: take(kind, &mut data, "label")?,
                tags: take(kind, &mut data, "tags")?,
            },
            "comment.add" => Self::CommentAdd {
                issue: take(kind, &mut data, "issue")?,
                body: take(kind, &mut data, "body")?,
                source: take_optional(kind, &mut data, "source")?,
                external_id: take_optional(kind, &mut data, "external_id")?,
            },
            "comment.edit" => Self::CommentEdit {
                body: take(kind, &mut data, "body")?,
            },
            "comment.delete" => Self::CommentDelete,
            "link.add" => Self::LinkAdd {
                link_type: take(kind, &mut data, "link_type")?,
                link: take(kind, &mut data, "link")?,
                external_id: take_optional(kind, &mut data, "external_id")?,
            },
            "link.remove" => Self::LinkRemove {
                link_type: take(kind, &mut data, "link_type")?,
                link: take(kind, &mut data, "link")?,
                tags: take(kind, &mut data, "tags")?,
            },
            "sprint.create" => Self::SprintCreate {
                project: take(kind, &mut data, "project")?,
                seq: take(kind, &mut data, "seq")?,
                external_id: take_optional(kind, &mut data, "external_id")?,
                fields: std::mem::take(&mut data),
            },
            "sprint.set" => Self::SprintSet {
                fields: std::mem::take(&mut data),
            },
            "sprint.rekey" => Self::SprintRekey {
                seq: take(kind, &mut data, "seq")?,
            },
            "sprint.delete" => Self::SprintDelete,
            "sprint.member.add" => Self::SprintMemberAdd {
                issue: take(kind, &mut data, "issue")?,
            },
            "sprint.member.remove" => Self::SprintMemberRemove {
                issue: take(kind, &mut data, "issue")?,
                tags: take(kind, &mut data, "tags")?,
                retract: take_optional(kind, &mut data, "retract")?.unwrap_or_default(),
            },
            "view.put" => Self::ViewPut {
                definition: take(kind, &mut data, "definition")?,
            },
            "view.delete" => Self::ViewDelete,
            "recur.put" => Self::RecurPut {
                definition: take(kind, &mut data, "definition")?,
            },
            "recur.delete" => Self::RecurDelete,
            "recur.occur" => Self::RecurOccur {
                date: take(kind, &mut data, "date")?,
                issue: take(kind, &mut data, "issue")?,
                seq: take_optional(kind, &mut data, "seq")?,
            },
            "project.set" => Self::ProjectSet {
                fields: std::mem::take(&mut data),
            },
            _ => return Err(OpError::UnknownOp(kind.to_owned())),
        };
        if !data.is_empty() && !matches!(operation, Self::IssueCreate { .. } | Self::SprintCreate { .. }) {
            return Err(invalid_data(kind, format!("unexpected keys: {:?}", data.keys())));
        }
        Ok(operation)
    }
}

fn insert<T: Serialize>(data: &mut BTreeMap<String, Value>, key: &str, value: T) {
    data.insert(
        key.to_owned(),
        serde_json::to_value(value).expect("operation values are JSON serializable"),
    );
}

fn take<T: DeserializeOwned>(kind: &str, data: &mut BTreeMap<String, Value>, key: &str) -> Result<T, OpError> {
    let value = data.remove(key).ok_or_else(|| invalid_data(kind, format!("missing key {key}")))?;
    serde_json::from_value(value).map_err(|error| invalid_data(kind, format!("invalid key {key}: {error}")))
}

fn take_optional<T: DeserializeOwned>(kind: &str, data: &mut BTreeMap<String, Value>, key: &str) -> Result<Option<T>, OpError> {
    data.remove(key)
        .map(|value| serde_json::from_value(value).map_err(|error| invalid_data(kind, format!("invalid key {key}: {error}"))))
        .transpose()
}

fn invalid_data(kind: &str, message: String) -> OpError {
    OpError::InvalidData {
        op: kind.to_owned(),
        message,
    }
}
