//! Machine-local group membership and the journal for multi-ledger sprint creation.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::i18n::{Lang, SprintGroupMessage as Message, sprint_group_message};
use crate::store::ledger;
use crate::store::sprints::SprintFields;
use crate::sync::EntityUid;

use super::{CreateRequest, StoreProject};

pub(super) type Members = BTreeMap<String, EntityUid>;

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GroupFile {
    #[serde(default)]
    pub groups: Vec<Group>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Group {
    pub members: Members,
    pub creation: Option<Creation>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Creation {
    pub origin: Origin,
    pub fields: SprintFields,
    pub projects: BTreeMap<String, EntityUid>,
    pub pending: bool,
}

#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Origin {
    Create { request: CreateRequest },
    Link { source: EntityUid, target: StoreProject },
    Next { source: Members },
}

pub(super) fn path(registry: &Path) -> PathBuf {
    registry.with_file_name("sprint-groups.toml")
}

pub(super) fn lock(path: &Path) -> AppResult<File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("lock"))?;
    file.lock()?;
    Ok(file)
}

impl GroupFile {
    pub fn read(path: &Path, lang: Lang) -> AppResult<Self> {
        let invalid = |reason: &str| AppError::Invalid(sprint_group_message(lang, Message::InvalidFile(path, reason)));
        let mut groups: Self = match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|error| invalid(&error.to_string()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => match fs::symlink_metadata(path) {
                Err(missing) if missing.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
                _ => return Err(error.into()),
            },
            Err(error) => return Err(error.into()),
        };
        groups.groups.retain(|group| group.members.len() != 1);
        let mut seen = BTreeSet::new();
        for group in &groups.groups {
            validate_members(&group.members).map_err(|message| invalid(&sprint_group_message(lang, message)))?;
            for uid in group.members.values() {
                if !seen.insert(*uid) {
                    return Err(invalid(&sprint_group_message(lang, Message::DuplicateUid)));
                }
            }
            if let Some(creation) = &group.creation {
                creation.fields.validate().map_err(|error| invalid(&error.render(false, lang)))?;
                match &creation.origin {
                    Origin::Create { request } => {
                        if !request.stores.iter().map(|spec| &spec.store).eq(group.members.keys())
                            || !creation.projects.keys().eq(group.members.keys())
                        {
                            return Err(invalid(&sprint_group_message(lang, Message::InvalidPlan)));
                        }
                    }
                    Origin::Link { source, target } => {
                        if group.members.len() != 2
                            || !creation.projects.keys().eq([&target.store])
                            || !group.members.values().any(|uid| uid == source)
                            || group.members.get(&target.store).is_none_or(|uid| uid == source)
                        {
                            return Err(invalid(&sprint_group_message(lang, Message::InvalidPlan)));
                        }
                    }
                    Origin::Next { source } => {
                        validate_members(source).map_err(|message| invalid(&sprint_group_message(lang, message)))?;
                        if !source.keys().eq(group.members.keys())
                            || !creation.projects.is_empty()
                            || source.values().any(|uid| group.members.values().any(|member| member == uid))
                        {
                            return Err(invalid(&sprint_group_message(lang, Message::InvalidPlan)));
                        }
                    }
                }
            }
        }
        Ok(groups)
    }

    pub fn save(&self, path: &Path) -> AppResult<()> {
        let text = toml::to_string_pretty(self).map_err(|error| AppError::Internal(error.to_string()))?;
        ledger::write_atomically(path, text.as_bytes())
    }

    pub fn by_uid(&self, uid: EntityUid) -> Option<usize> {
        self.groups.iter().position(|group| group.members.values().any(|member| *member == uid))
    }

    pub fn by_member(&self, store: &str, uid: EntityUid) -> Option<usize> {
        self.groups.iter().position(|group| group.members.get(store) == Some(&uid))
    }

    pub fn by_origin(&self, origin: &Origin) -> Option<usize> {
        self.groups
            .iter()
            .position(|group| group.creation.as_ref().is_some_and(|creation| creation.origin == *origin))
    }
}

fn validate_members(members: &Members) -> Result<(), Message<'static>> {
    if members.is_empty()
        || members.keys().any(|name| ledger::validate_name(name).is_err())
        || members.values().collect::<BTreeSet<_>>().len() != members.len()
    {
        Err(Message::InvalidMembers)
    } else {
        Ok(())
    }
}
