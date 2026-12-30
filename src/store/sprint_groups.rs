//! Coordinate sprints across registered ledgers. Only the registry beside stores.toml knows
//! about membership and pending creation. Each ledger writes its own ordinary sprint operations.

mod file;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::PathBuf;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::i18n::{Lang, SprintGroupMessage as Message, sprint_group_message};
use crate::sync::{EntityUid, SystemUlidGenerator};

use super::ledger::{self, Registry};
use super::sprints::{Completion, EditSprintInput, SprintAt, SprintData, SprintFields, checked_next_sprint_fields};
use super::{LedgerNames, Store};
use file::{Creation, Group, GroupFile, Members, Origin};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreProject {
    pub store: String,
    pub project: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRequest {
    pub stores: Vec<StoreProject>,
    pub name: Option<String>,
    pub start: Option<String>,
    pub end: Option<String>,
}

#[derive(Debug)]
pub struct SprintId {
    pub store: String,
    pub number: i64,
}

pub enum CarryOver {
    Backlog,
    New,
    Group(SprintId),
}

pub enum LinkedAction {
    Start,
    Edit(EditSprintInput),
    Complete(CarryOver),
    Delete { yes: bool },
}

#[derive(Debug, Serialize)]
pub struct SprintSummary {
    pub id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provisional_id: Option<String>,
    pub project: String,
    pub name: String,
    pub start: Option<String>,
    pub end: Option<String>,
    pub state: String,
}

impl From<&SprintData> for SprintSummary {
    fn from(sprint: &SprintData) -> Self {
        Self {
            id: sprint.id,
            provisional_id: sprint.provisional_id.clone(),
            project: sprint.project.clone(),
            name: sprint.name.clone(),
            start: sprint.start.clone(),
            end: sprint.end.clone(),
            state: sprint.state.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Applied,
    Already,
    Failed,
}

#[derive(Debug, Serialize)]
pub struct SideResult {
    pub store: String,
    pub sprint: Option<SprintSummary>,
    pub status: Status,
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<SprintSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_count: Option<usize>,
}

#[derive(Serialize)]
pub struct GroupResult {
    pub schema: &'static str,
    pub results: Vec<SideResult>,
    pub mismatch: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl GroupResult {
    pub fn failed(&self) -> bool {
        self.reason.is_some() || self.results.iter().any(|entry| entry.status == Status::Failed)
    }
}

#[derive(Serialize)]
pub struct GroupSide {
    pub store: String,
    pub sprint: Option<SprintSummary>,
    pub reason: Option<String>,
}

#[derive(Serialize)]
pub struct ListedGroup {
    pub sides: Vec<GroupSide>,
    pub mismatch: bool,
    pub pending: bool,
}

#[derive(Serialize)]
pub struct GroupsReport {
    pub schema: &'static str,
    pub groups: Vec<ListedGroup>,
    pub candidates: Vec<Vec<GroupSide>>,
}

pub struct SprintGroups {
    registry: Registry,
    path: PathBuf,
    data: GroupFile,
    lang: Lang,
    _lock: File,
}

/// Reads membership for a local command without changing the group file.
pub fn has_group(store: &Store, number: i64, lang: Lang) -> AppResult<bool> {
    let Some(name) = &store.names().store else { return Ok(false) };
    let uid = store.sprint_uid_at(SprintAt::Number(number))?;
    let data = GroupFile::read(&file::path(&ledger::stores_file()?), lang)?;
    Ok(data.groups.iter().any(|group| group.members.get(name) == Some(&uid)))
}

impl SprintGroups {
    pub fn open(registry: Registry, lang: Lang) -> AppResult<Self> {
        let path = file::path(&registry.file);
        let lock = file::lock(&path)?;
        let data = GroupFile::read(&path, lang)?;
        Ok(Self {
            registry,
            path,
            data,
            lang,
            _lock: lock,
        })
    }

    pub fn list(registry: &Registry, all: bool, lang: Lang) -> AppResult<GroupsReport> {
        let data = GroupFile::read(&file::path(&registry.file), lang)?;
        let mut stores = BTreeMap::new();
        for entry in &registry.stores {
            stores.insert(&entry.name, open_store(registry, &entry.name, lang).map(|(store, _)| store));
        }
        let groups = data
            .groups
            .iter()
            .map(|group| {
                let sides = group
                    .members
                    .iter()
                    .map(|(name, uid)| {
                        let sprint = stores
                            .get(name)
                            .and_then(|store| store.as_ref().ok())
                            .and_then(|store| store.sprint_by_uid(*uid).ok())
                            .map(|view| SprintSummary::from(&view.sprint));
                        GroupSide {
                            store: name.clone(),
                            reason: sprint.is_none().then(|| sprint_group_message(lang, Message::Unavailable)),
                            sprint,
                        }
                    })
                    .collect::<Vec<_>>();
                ListedGroup {
                    mismatch: mismatch(sides.iter().filter_map(|side| side.sprint.as_ref())),
                    pending: group.creation.as_ref().is_some_and(|creation| creation.pending),
                    sides,
                }
            })
            .filter(|group| {
                all || !group
                    .sides
                    .iter()
                    .all(|side| side.sprint.as_ref().is_some_and(|sprint| sprint.state == "closed"))
            })
            .collect();
        let mut periods: BTreeMap<_, Vec<GroupSide>> = BTreeMap::new();
        for (name, store) in stores {
            let Ok(store) = store else { continue };
            for project in store.projects()?.projects {
                for sprint in store.sprints(&project.key, &["active".into(), "future".into()])?.sprints {
                    let (Some(start), Some(end)) = (&sprint.start, &sprint.end) else {
                        continue;
                    };
                    if data.by_uid(store.sprint_uid_at(SprintAt::Row(sprint.row))?).is_none() {
                        periods.entry((start.clone(), end.clone())).or_default().push(GroupSide {
                            store: name.clone(),
                            sprint: Some(SprintSummary::from(&sprint)),
                            reason: None,
                        });
                    }
                }
            }
        }
        let candidates = periods
            .into_values()
            .filter(|sides| sides.first().is_some_and(|first| sides.iter().any(|side| side.store != first.store)))
            .collect();
        Ok(GroupsReport {
            schema: "rs-tickets.sprint-groups/v1",
            groups,
            candidates,
        })
    }

    pub fn create(&mut self, mut request: CreateRequest, actor: &str, finish: impl FnMut(&str, &mut Store)) -> AppResult<GroupResult> {
        let order = request.stores.iter().map(|spec| spec.store.clone()).collect::<Vec<_>>();
        request.stores.sort_by(|a, b| a.store.cmp(&b.store));
        if request.stores.len() < 2 || request.stores.windows(2).any(|pair| pair[0].store == pair[1].store) {
            return Err(self.invalid(Message::DistinctStores));
        }
        let origin = Origin::Create { request: request.clone() };
        let mut batch = self.batch(&order);
        let prior = self.data.groups.iter().rposition(|group| {
            group.creation.as_ref().is_some_and(|creation| {
                creation.origin == origin
                    && (creation.pending
                        || (request.start.is_some()
                            && batch.sides.iter().all(|side| {
                                side.store
                                    .as_ref()
                                    .is_some_and(|store| store.sprint_by_uid(group.members[&side.result.store]).is_ok())
                            })))
            })
        });
        let group = if let Some(index) = prior {
            self.data.groups[index].clone()
        } else {
            let today = crate::clock::today()?;
            let mut start = today;
            let mut projects = BTreeMap::new();
            batch.prepare(|name, store, _| {
                let spec = request.stores.iter().find(|spec| spec.store == name).expect("requested store");
                let project = select_project(store, spec, self.lang)?;
                if request.start.is_none() {
                    start = start.max(store.default_sprint_start(&project, today)?);
                }
                projects.insert(name.to_owned(), store.group_project_uid(&project)?);
                Ok(Write::None)
            });
            if batch.blocked() {
                return Ok(batch.report());
            }
            let fields = match SprintFields::with_defaults(request.name, request.start.as_deref(), request.end.as_deref(), start) {
                Ok(fields) => fields,
                Err(error) => return Ok(batch.shared_failure(&error)),
            };
            planned_group(new_members(projects.keys()), origin, fields, projects)
        };
        let creation = group.creation.as_ref().expect("planned group");
        batch.prepare(|name, store, result| prepare_create(store, result, group.members[name], creation.projects[name], creation));
        self.execute_creation(prior, group, batch, actor, finish)
    }

    pub fn link(&mut self, a: &SprintId, b: &SprintId) -> AppResult<GroupResult> {
        self.distinct(&a.store, &b.store)?;
        let mut batch = self.batch([&a.store, &b.store]);
        let mut members = Members::new();
        batch.prepare(|name, store, result| {
            let number = if name == a.store { a.number } else { b.number };
            let sprint = store.sprint(number, false)?.sprint;
            result.sprint = Some((&sprint).into());
            members.insert(name.to_owned(), store.sprint_uid_at(SprintAt::Row(sprint.row))?);
            Ok(Write::None)
        });
        if batch.blocked() {
            return Ok(batch.report());
        }
        if let Some(index) = self.existing_link(&members)? {
            self.require_finished(index)?;
            return Ok(batch.report());
        }
        self.data.groups.push(Group { members, creation: None });
        self.data.save(&self.path)?;
        batch.mark_applied();
        Ok(batch.report())
    }

    pub fn link_create(
        &mut self,
        source: &SprintId,
        target: StoreProject,
        actor: &str,
        finish: impl FnMut(&str, &mut Store),
    ) -> AppResult<GroupResult> {
        self.distinct(&source.store, &target.store)?;
        let mut batch = self.batch([&source.store, &target.store]);
        let mut source_sprint = None;
        batch.prepare(|name, store, result| {
            if name == source.store {
                let sprint = store.sprint(source.number, false)?.sprint;
                result.sprint = Some((&sprint).into());
                source_sprint = Some((store.sprint_uid_at(SprintAt::Row(sprint.row))?, sprint));
            }
            Ok(Write::None)
        });
        if batch.blocked() {
            return Ok(batch.report());
        }
        let (uid, sprint) = source_sprint.expect("source validated");
        let origin = Origin::Link {
            source: uid,
            target: target.clone(),
        };
        let prior = self.data.by_origin(&origin);
        let group = if let Some(index) = prior {
            self.data.groups[index].clone()
        } else {
            if self.data.by_uid(uid).is_some() {
                return Err(self.invalid(Message::BelongsToOtherGroup));
            }
            let mut project = None;
            batch.prepare(|name, store, _| {
                if name == target.store {
                    project = Some(store.group_project_uid(&select_project(store, &target, self.lang)?)?);
                }
                Ok(Write::None)
            });
            if batch.blocked() {
                return Ok(batch.report());
            }
            let projects = BTreeMap::from([(target.store.clone(), project.expect("target project validated"))]);
            let mut members = new_members([&target.store]);
            members.insert(source.store.clone(), uid);
            planned_group(
                members,
                origin,
                SprintFields {
                    name: sprint.name,
                    start: sprint.start,
                    end: sprint.end,
                },
                projects,
            )
        };
        let creation = group.creation.as_ref().expect("planned group");
        batch.prepare(|name, store, result| {
            if name == target.store {
                return prepare_create(store, result, group.members[name], creation.projects[name], creation);
            }
            Ok(Write::None)
        });
        self.execute_creation(prior, group, batch, actor, finish)
    }

    pub fn unlink(&mut self, source: &SprintId, force: bool) -> AppResult<GroupResult> {
        let (store, uid) = self.resolve(source, true)?;
        let index = self.group_index(&source.store, uid)?;
        let blocks_unlink = |i, group: &Group| {
            group.creation.as_ref().is_some_and(|creation| {
                creation.pending
                    && (i == index || matches!(&creation.origin, Origin::Next { source: members } if members.get(&source.store) == Some(&uid)))
            })
        };
        for (i, group) in self.data.groups.iter_mut().enumerate() {
            if blocks_unlink(i, group) {
                if !force {
                    return Err(AppError::Invalid(sprint_group_message(self.lang, Message::PendingCreation)));
                }
                group
                    .members
                    .retain(|name, uid| open_store(&self.registry, name, self.lang).is_ok_and(|(store, _)| store.sprint_by_uid(*uid).is_ok()));
                group.creation = None;
            }
        }
        let group = &mut self.data.groups[index];
        group.members.remove(&source.store);
        group.creation = None;
        self.data.groups.retain(|group| group.members.len() >= 2);
        self.data.save(&self.path)?;
        let sprint = store.sprint_by_uid(uid).ok().map(|view| (&view.sprint).into());
        Ok(make_report(vec![SideResult {
            store: source.store.clone(),
            sprint,
            status: Status::Applied,
            reason: None,
            next: None,
            issue_count: None,
        }]))
    }

    pub fn apply(&mut self, source: &SprintId, action: LinkedAction, actor: &str, finish: impl FnMut(&str, &mut Store)) -> AppResult<GroupResult> {
        let (_, uid) = self.resolve(source, matches!(action, LinkedAction::Delete { .. }))?;
        let index = self.group_index(&source.store, uid)?;
        self.require_finished(index)?;
        let members = self.data.groups[index].members.clone();
        let mut batch = self.batch(members.keys());
        let today = crate::clock::today()?;
        if matches!(action, LinkedAction::Complete(CarryOver::New)) {
            return self.complete_into_new(members, batch, today, actor, finish);
        }
        let targets = if let LinkedAction::Complete(CarryOver::Group(target)) = &action {
            let (_, target_uid) = self.resolve(target, false)?;
            let index = self
                .data
                .by_member(&target.store, target_uid)
                .ok_or_else(|| self.invalid(Message::CarryOverGroup))?;
            self.require_finished(index)?;
            let targets = &self.data.groups[index].members;
            if !members.keys().all(|name| targets.contains_key(name)) || targets == &members {
                return Err(self.invalid(Message::CarryOverGroup));
            }
            Some(targets)
        } else {
            None
        };
        batch.prepare(|name, store, result| {
            let sprint = match store.sprint_by_uid(members[name]) {
                Ok(sprint) => sprint.sprint,
                Err(AppError::NotFound(_)) if matches!(action, LinkedAction::Delete { .. }) && store.sprint_was_deleted(members[name])? => {
                    result.issue_count = Some(0);
                    return Ok(Write::None);
                }
                Err(err) => return Err(err),
            };
            result.sprint = Some((&sprint).into());
            let row = sprint.row;
            match &action {
                LinkedAction::Start if matches!(sprint.state.as_str(), "active" | "closed") => Ok(Write::None),
                LinkedAction::Start => {
                    store.validate_group_start(row, today)?;
                    Ok(Write::Start(row))
                }
                LinkedAction::Edit(input) => {
                    if input.goal.is_some() {
                        return Err(self.invalid(Message::LocalGoal));
                    }
                    let fields = store.validate_group_edit(row, input)?;
                    if (fields.name, fields.start, fields.end) == (sprint.name, sprint.start, sprint.end) {
                        Ok(Write::None)
                    } else {
                        Ok(Write::Edit(row, input.clone()))
                    }
                }
                LinkedAction::Complete(_) => {
                    let target = targets
                        .map(|targets| store.sprint_by_uid(targets[name]))
                        .transpose()?
                        .map(|view| view.sprint);
                    if sprint.state == "closed" {
                        return Ok(Write::None);
                    }
                    let target = target.map(|sprint| sprint.row);
                    store.validate_group_complete(row, target, today)?;
                    Ok(Write::Complete(row, target))
                }
                LinkedAction::Delete { yes } => {
                    result.issue_count = Some(store.sprint_issue_count_at(SprintAt::Row(row))?);
                    if sprint.state == "closed" {
                        // Use the same workflow rule as single-ledger deletion.
                        return Err(super::sprints::closed_sprint_delete_error());
                    }
                    if !yes {
                        return Err(self.invalid(Message::ConfirmDelete));
                    }
                    Ok(Write::Delete(row))
                }
            }
        });
        batch.execute(actor, finish);
        Ok(batch.report())
    }

    fn complete_into_new(
        &mut self,
        members: Members,
        mut batch: Batch,
        today: Date,
        actor: &str,
        finish: impl FnMut(&str, &mut Store),
    ) -> AppResult<GroupResult> {
        let origin = Origin::Next { source: members.clone() };
        let prior = self.data.by_origin(&origin);
        let mut latest_end = None::<Date>;
        let mut sources = BTreeMap::new();
        batch.prepare(|name, store, result| {
            let sprint = store.sprint_by_uid(members[name])?.sprint;
            result.sprint = Some((&sprint).into());
            if sprint.state != "closed" {
                store.validate_group_complete(sprint.row, None, today)?;
            }
            if prior.is_none() {
                latest_end = latest_end.max(sprint.end.as_deref().map(super::sprints::parse_date).transpose()?);
            }
            sources.insert(name.to_owned(), sprint);
            Ok(Write::None)
        });
        if batch.blocked() {
            return Ok(batch.report());
        }
        let group = match prior {
            Some(index) => self.data.groups[index].clone(),
            None => {
                let (name, start, end) = match checked_next_sprint_fields(latest_end, today) {
                    Ok(fields) => fields,
                    Err(error) => return Ok(batch.shared_failure(&error)),
                };
                planned_group(
                    new_members(members.keys()),
                    origin,
                    SprintFields::dated(name, start, end),
                    BTreeMap::new(),
                )
            }
        };
        let creation = group.creation.as_ref().expect("planned group");
        batch.prepare(|name, store, result| {
            let source = &sources[name];
            let uid = group.members[name];
            match store.sprint_by_uid(uid) {
                Ok(next) => {
                    result.next = Some((&next.sprint).into());
                    if source.state == "closed" {
                        return Ok(Write::None);
                    }
                    store.validate_group_complete(source.row, Some(next.sprint.row), today)?;
                    return Ok(Write::Complete(source.row, Some(next.sprint.row)));
                }
                Err(AppError::NotFound(_)) if creation.pending => {}
                Err(error) => return Err(error),
            }
            store.validate_planned_sprint(uid, &source.project, &creation.fields)?;
            Ok(Write::CompleteNew {
                row: source.row,
                closed_project: (source.state == "closed").then(|| source.project.clone()),
                uid,
                fields: creation.fields.clone(),
            })
        });
        self.execute_creation(prior, group, batch, actor, finish)
    }

    fn execute_creation(
        &mut self,
        prior: Option<usize>,
        group: Group,
        mut batch: Batch,
        actor: &str,
        finish: impl FnMut(&str, &mut Store),
    ) -> AppResult<GroupResult> {
        if batch.blocked() {
            return Ok(batch.report());
        }
        let index = match prior {
            Some(index) => index,
            None => {
                let index = self.data.groups.len();
                self.data.groups.push(group);
                self.data.save(&self.path)?;
                index
            }
        };
        batch.execute(actor, finish);
        let mut report = batch.report();
        if !report.failed() && self.data.groups[index].creation.as_ref().is_some_and(|creation| creation.pending) {
            self.data.groups[index].creation.as_mut().expect("planned group").pending = false;
            if let Err(error) = self.data.save(&self.path) {
                self.data.groups[index].creation.as_mut().expect("planned group").pending = true;
                report.reason = Some(error.render(false, self.lang));
            }
        }
        Ok(report)
    }

    fn resolve(&self, spec: &SprintId, allow_deleted: bool) -> AppResult<(Store, EntityUid)> {
        let (store, _) = open_store(&self.registry, &spec.store, self.lang)?;
        match store.sprint_uid_at(SprintAt::Number(spec.number)) {
            Ok(uid) => Ok((store, uid)),
            Err(error @ AppError::NotFound(_)) if allow_deleted => {
                let mut deleted = BTreeSet::new();
                for uid in self.data.groups.iter().filter_map(|group| group.members.get(&spec.store)) {
                    if store.sprint_was_deleted(*uid)? {
                        deleted.insert(*uid);
                    }
                }
                if let (Some(root), Ok(number)) = (store.ledger_root(), u64::try_from(spec.number))
                    && !deleted.is_empty()
                    && let Some(uid) = ledger::deleted_sprint_uid(root, &deleted, number)?
                {
                    return Ok((store, uid));
                }
                Err(error)
            }
            Err(error) => Err(error),
        }
    }

    fn group_index(&self, store: &str, uid: EntityUid) -> AppResult<usize> {
        self.data.by_member(store, uid).ok_or_else(|| self.invalid(Message::NoGroup))
    }

    fn require_finished(&self, index: usize) -> AppResult<()> {
        if self.data.groups[index].creation.as_ref().is_some_and(|creation| creation.pending) {
            return Err(self.invalid(Message::PendingCreation));
        }
        Ok(())
    }

    fn existing_link(&self, members: &Members) -> AppResult<Option<usize>> {
        for uid in members.values() {
            if let Some(index) = self.data.by_uid(*uid) {
                if members.iter().all(|(name, uid)| self.data.groups[index].members.get(name) == Some(uid)) {
                    return Ok(Some(index));
                }
                return Err(self.invalid(Message::BelongsToOtherGroup));
            }
        }
        Ok(None)
    }

    fn distinct(&self, a: &str, b: &str) -> AppResult<()> {
        if a == b { Err(self.invalid(Message::DistinctStores)) } else { Ok(()) }
    }

    fn invalid(&self, message: Message<'_>) -> AppError {
        AppError::Invalid(sprint_group_message(self.lang, message))
    }

    fn batch<'a>(&self, names: impl IntoIterator<Item = &'a String>) -> Batch {
        Batch::open(&self.registry, names, self.lang)
    }
}

fn open_store(registry: &Registry, name: &str, lang: Lang) -> AppResult<(Store, String)> {
    let entry = registry
        .stores
        .iter()
        .find(|entry| entry.name == name)
        .ok_or_else(|| AppError::NotFound(sprint_group_message(lang, Message::Unregistered(name))))?;
    let info = ledger::read_ledger(&entry.path)?;
    let mut store = Store::open(&ledger::database_of(&entry.path))?;
    store.set_names(LedgerNames::new(Some(name.to_owned()), registry.default.clone()));
    Ok((store, info.ledger_id))
}

fn select_project(store: &Store, spec: &StoreProject, lang: Lang) -> AppResult<String> {
    let project = if let Some(project) = &spec.project {
        store.resolve_project_key(project)?
    } else {
        let projects = store.projects()?;
        let [project] = projects.projects.as_slice() else {
            return Err(AppError::Invalid(sprint_group_message(lang, Message::ProjectRequired(&spec.store))));
        };
        project.key.clone()
    };
    Ok(project)
}

fn new_members<'a>(names: impl IntoIterator<Item = &'a String>) -> Members {
    names
        .into_iter()
        .map(|name| (name.clone(), EntityUid::generate(&mut SystemUlidGenerator)))
        .collect()
}

fn planned_group(members: Members, origin: Origin, fields: SprintFields, projects: BTreeMap<String, EntityUid>) -> Group {
    Group {
        members,
        creation: Some(Creation {
            origin,
            fields,
            projects,
            pending: true,
        }),
    }
}

fn prepare_create(store: &Store, result: &mut SideResult, uid: EntityUid, project: EntityUid, creation: &Creation) -> AppResult<Write> {
    match store.sprint_by_uid(uid) {
        Ok(view) => {
            result.sprint = Some((&view.sprint).into());
            Ok(Write::None)
        }
        Err(AppError::NotFound(_)) if creation.pending => {
            let project = store.group_project_key(project)?;
            store.validate_planned_sprint(uid, &project, &creation.fields)?;
            Ok(Write::Create(uid, project, creation.fields.clone()))
        }
        Err(error) => Err(error),
    }
}

fn mismatch<'a>(mut sprints: impl Iterator<Item = &'a SprintSummary>) -> bool {
    let Some(first) = sprints.next() else { return false };
    sprints.any(|sprint| (&sprint.name, &sprint.start, &sprint.end, &sprint.state) != (&first.name, &first.start, &first.end, &first.state))
}

fn make_report(results: Vec<SideResult>) -> GroupResult {
    GroupResult {
        schema: "rs-tickets.sprint-group-result/v1",
        reason: None,
        mismatch: mismatch(results.iter().filter_map(|side| side.sprint.as_ref())),
        results,
    }
}

enum Write {
    None,
    Start(i64),
    Edit(i64, EditSprintInput),
    Complete(i64, Option<i64>),
    Delete(i64),
    Create(EntityUid, String, SprintFields),
    CompleteNew {
        row: i64,
        closed_project: Option<String>,
        uid: EntityUid,
        fields: SprintFields,
    },
}

impl Write {
    fn apply(self, store: &mut Store, result: &mut SideResult, actor: &str) -> AppResult<()> {
        let sprint = match self {
            Self::None => return Ok(()),
            Self::Start(row) => store.start_sprint_at(SprintAt::Row(row), actor)?.sprint,
            Self::Edit(row, input) => store.edit_sprint_at(SprintAt::Row(row), input, actor)?.sprint,
            Self::Complete(row, target) => {
                store
                    .complete_sprint_with(SprintAt::Row(row), Completion::Existing(target.map(SprintAt::Row)), true, actor)?
                    .0
                    .sprint
            }
            Self::Delete(row) => {
                result.issue_count = Some(store.delete_sprint_at(SprintAt::Row(row), actor)?.returned_to_backlog.len());
                return Ok(());
            }
            Self::Create(uid, project, fields) => store.create_planned_sprint(uid, &project, &fields, actor)?.sprint,
            Self::CompleteNew {
                row,
                closed_project: Some(project),
                uid,
                fields,
            } => {
                result.next = Some((&store.create_planned_sprint(uid, &project, &fields, actor)?.sprint).into());
                store.sprint_by_row(row, false)?.sprint
            }
            Self::CompleteNew {
                row,
                closed_project: None,
                uid,
                fields,
            } => {
                let (completed, next) = store.complete_sprint_with(SprintAt::Row(row), Completion::Planned(uid, &fields), true, actor)?;
                result.next = next.map(|next| (&next.sprint).into());
                completed.sprint
            }
        };
        result.sprint = Some((&sprint).into());
        Ok(())
    }
}

struct Side {
    result: SideResult,
    store: Option<Store>,
    write: Write,
}

struct Batch {
    sides: Vec<Side>,
    lang: Lang,
}

impl Batch {
    fn open<'a>(registry: &Registry, names: impl IntoIterator<Item = &'a String>, lang: Lang) -> Self {
        let mut ledger_ids = BTreeSet::new();
        let sides = names
            .into_iter()
            .map(|name| {
                let mut result = SideResult {
                    store: name.clone(),
                    sprint: None,
                    status: Status::Already,
                    reason: None,
                    issue_count: None,
                    next: None,
                };
                let store = match open_store(registry, name, lang) {
                    Ok((store, id)) if ledger_ids.insert(id.clone()) => Some(store),
                    Ok(_) => {
                        result.reason = Some(sprint_group_message(lang, Message::SameLedger));
                        None
                    }
                    Err(error) => {
                        result.reason = Some(format!(
                            "{} · {}",
                            sprint_group_message(lang, Message::Unavailable),
                            error.render(false, lang)
                        ));
                        None
                    }
                };
                Side {
                    result,
                    store,
                    write: Write::None,
                }
            })
            .collect();
        Self { sides, lang }
    }

    fn prepare(&mut self, mut check: impl FnMut(&str, &Store, &mut SideResult) -> AppResult<Write>) {
        for side in &mut self.sides {
            if let Some(store) = &side.store {
                let name = side.result.store.clone();
                match check(&name, store, &mut side.result) {
                    Ok(write) => side.write = write,
                    Err(error) => side.result.reason = Some(error.render(false, self.lang)),
                }
            }
        }
    }

    fn blocked(&self) -> bool {
        self.sides.iter().any(|side| side.result.reason.is_some())
    }

    fn mark_applied(&mut self) {
        for side in &mut self.sides {
            side.result.status = Status::Applied;
        }
    }

    fn execute(&mut self, actor: &str, mut finish: impl FnMut(&str, &mut Store)) {
        if self.blocked() {
            return;
        }
        for side in &mut self.sides {
            let write = std::mem::replace(&mut side.write, Write::None);
            if matches!(write, Write::None) {
                continue;
            }
            let store = side.store.as_mut().expect("preflight opened the store");
            match write.apply(store, &mut side.result, actor) {
                Ok(()) => side.result.status = Status::Applied,
                Err(error) => {
                    side.result.status = Status::Failed;
                    side.result.reason = Some(error.render(false, self.lang));
                }
            }
            finish(&side.result.store, store);
        }
    }

    fn shared_failure(mut self, error: &AppError) -> GroupResult {
        let reason = error.render(false, self.lang);
        for side in &mut self.sides {
            side.result.reason = Some(reason.clone());
        }
        self.report()
    }

    fn report(self) -> GroupResult {
        let blocked = self.blocked() && self.sides.iter().all(|side| side.result.status == Status::Already);
        make_report(
            self.sides
                .into_iter()
                .map(|side| {
                    let mut result = side.result;
                    if blocked {
                        result.status = Status::Failed;
                        if result.reason.is_none() {
                            result.reason = Some(sprint_group_message(self.lang, Message::PreflightStopped));
                        }
                    }
                    result
                })
                .collect(),
        )
    }
}
