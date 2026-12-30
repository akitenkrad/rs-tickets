//! The sprint selection and rows shared by Planning and Sprint in the view of every ledger.

use std::time::SystemTime;

use crate::store::sprint_groups::{SprintGroups, SprintMember};
use crate::sync::EntityUid;

use super::*;

type Members = BTreeMap<String, EntityUid>;

pub(crate) struct Side {
    pub store: String,
    pub sprint: SprintData,
}

pub(crate) struct Selection {
    pub members: Members,
    pub sides: Vec<Side>,
}

impl Selection {
    pub fn title(&self) -> String {
        let side = &self.sides[0];
        if self.members.len() == 1 {
            format!("{}:{}", side.store, side.sprint.name)
        } else {
            side.sprint.name.clone()
        }
    }

    fn active(&self) -> bool {
        self.sides.iter().any(|side| side.sprint.state == "active")
    }

    fn navigable(&self) -> bool {
        self.active() || self.sides.iter().any(|side| side.sprint.state == "future")
    }

    fn start(&self) -> Option<&str> {
        self.sides.iter().filter_map(|side| side.sprint.start.as_deref()).min()
    }

    fn includes(&self, store: &str, uid: EntityUid) -> bool {
        self.members.get(store) == Some(&uid)
    }
}

#[derive(Default)]
pub(crate) struct Totals {
    pub complete: usize,
    pub count: usize,
    pub points: f64,
    pub unestimated: usize,
    pub velocity: Option<f64>,
}

#[derive(Default)]
pub(crate) struct View {
    groups: Vec<Selection>,
    selected: Option<usize>,
    pub from_search: bool,
    showing_done: BTreeSet<SprintMember>,
    stamp: Option<SystemTime>,
    pub totals: BTreeMap<String, Totals>,
    pub averages: BTreeMap<String, Option<f64>>,
    projects: BTreeMap<String, String>,
    preferred: Vec<SprintMember>,
}

impl View {
    pub fn project(&self, name: &str) -> Option<&str> {
        self.selected()
            .and_then(|group| group.sides.iter().find(|side| side.store == name))
            .map(|side| side.sprint.project.as_str())
            .or_else(|| self.projects.get(name).map(String::as_str))
    }

    pub fn prefer(&mut self, members: Vec<SprintMember>) {
        self.preferred = members;
    }

    pub fn selected(&self) -> Option<&Selection> {
        self.selected.and_then(|index| self.groups.get(index))
    }

    fn search_indices(&self, needle: String) -> impl Iterator<Item = (usize, &Selection)> {
        self.groups.iter().enumerate().filter(move |(_, group)| {
            needle.is_empty()
                || group.title().to_lowercase().contains(&needle)
                || group.sides.iter().any(|side| {
                    format!("{}:{}", side.store, side.sprint.name).to_lowercase().contains(&needle)
                        || side.sprint.start.as_ref().is_some_and(|date| date.contains(&needle))
                        || side.sprint.end.as_ref().is_some_and(|date| date.contains(&needle))
                })
        })
    }

    pub fn search(&self, needle: String) -> impl Iterator<Item = &Selection> {
        self.search_indices(needle).map(|(_, group)| group)
    }

    pub fn toggle_done(&mut self) {
        let Some(group) = self.selected() else { return };
        let members = group.members.clone();
        let show = !members
            .iter()
            .all(|(store, &uid)| self.showing_done.contains(&SprintMember { store: store.clone(), uid }));
        for (store, uid) in members {
            let member = SprintMember { store, uid };
            if show {
                self.showing_done.insert(member);
            } else {
                self.showing_done.remove(&member);
            }
        }
    }
}

fn qualifies(name: &str, mut issue: ListIssue) -> ListIssue {
    issue.key = format!("{name}:{}", issue.key);
    issue.parent = issue.parent.map(|key| format!("{name}:{key}"));
    issue
}

impl App {
    pub(crate) fn ledger_sprint_view(&self) -> Option<&View> {
        self.all_stores.then_some(&self.ledger_sprints)
    }

    pub(super) fn showing_ledger_sprints(&self) -> bool {
        matches!(self.screen, Screen::Sprint | Screen::Planning)
            || self.screen == Screen::Detail && matches!(self.detail_return, Screen::Sprint | Screen::Planning)
    }

    fn ledger_sprint_stamp(&self) -> Option<SystemTime> {
        SprintGroups::modified_at(self.ledgers.registry_file.as_deref()?)
    }

    pub(super) fn ledger_sprint_file_changed(&self) -> bool {
        self.all_stores && self.showing_ledger_sprints() && self.ledger_sprint_stamp() != self.ledger_sprints.stamp
    }

    pub(super) fn read_sprint_memberships(&self) -> AppResult<Vec<Members>> {
        self.ledgers
            .registry_file
            .as_deref()
            .map_or_else(|| Ok(Vec::new()), |path| SprintGroups::memberships(path, self.lang))
    }

    pub(super) fn reload_ledger_sprints(&mut self) -> AppResult<()> {
        let previous = self.ledger_sprints.selected();
        let keep_closed = self.ledger_sprints.from_search && previous.is_some_and(|group| !group.navigable());
        let previous = previous.map(|group| group.members.clone()).unwrap_or_default();
        let stamp = self.ledger_sprint_stamp();
        let memberships = match self.read_sprint_memberships() {
            Ok(memberships) => memberships,
            Err(error) => {
                self.report_error(&error);
                Vec::new()
            }
        };
        let positions = memberships
            .iter()
            .enumerate()
            .flat_map(|(index, members)| members.iter().map(move |(name, &uid)| ((name.as_str(), uid), index)))
            .collect::<BTreeMap<_, _>>();
        let mut groups = Vec::new();
        let mut seen = BTreeSet::new();
        let mut projects = BTreeMap::new();
        let mut failures = Vec::new();
        for entry in &self.ledgers.ledgers {
            let name = &entry.name;
            let Some(store) = self.store_named(name) else { continue };
            let result = (|| -> AppResult<_> {
                let query = config::load(store.path())?.tui.default_jql.map_or_else(|| default_query(store), Ok)?;
                let tree = store.issue_tree(&query, None, false)?;
                let store_projects = store.projects()?.projects;
                let project = tree
                    .groups
                    .iter()
                    .find_map(|group| {
                        group
                            .epic
                            .as_ref()
                            .or_else(|| group.tasks.first().map(|task| &task.issue))
                            .map(|issue| issue.project.clone())
                    })
                    .or_else(|| store_projects.first().map(|project| project.key.clone()));
                let mut sprints = Vec::new();
                for project in store_projects {
                    for sprint in store.sprints(&project.key, &[])?.sprints {
                        sprints.push((store.sprint_uid_at(SprintAt::Row(sprint.row))?, sprint));
                    }
                }
                Ok((project, sprints))
            })();
            let (project, sprints) = match result {
                Ok(value) => value,
                Err(error) => {
                    failures.push(format!("{name}: {}", error.render(false, self.lang)));
                    continue;
                }
            };
            if let Some(project) = project {
                projects.insert(name.clone(), project);
            }
            for (uid, sprint) in sprints {
                if let Some(&index) = positions.get(&(name.as_str(), uid)) {
                    if !seen.insert(index) {
                        continue;
                    }
                    let members = memberships[index].clone();
                    let sides = self
                        .ledgers
                        .ledgers
                        .iter()
                        .filter_map(|entry| {
                            let uid = *members.get(&entry.name)?;
                            let sprint = self.store_named(&entry.name)?.sprint_by_uid(uid).ok()?.sprint;
                            Some(Side {
                                store: entry.name.clone(),
                                sprint,
                            })
                        })
                        .collect::<Vec<_>>();
                    groups.push(Selection { members, sides });
                } else {
                    groups.push(Selection {
                        members: BTreeMap::from([(name.clone(), uid)]),
                        sides: vec![Side { store: name.clone(), sprint }],
                    });
                }
            }
        }
        groups.retain(|group| !group.sides.is_empty());
        let registered = self
            .ledgers
            .registry_file
            .as_deref()
            .and_then(|path| crate::store::ledger::registration_order(path).ok())
            .unwrap_or_default();
        let registration_order = |group: &Selection| {
            registered
                .iter()
                .chain(self.ledgers.ledgers.iter().map(|entry| &entry.name))
                .position(|name| group.members.contains_key(name))
                .unwrap_or(usize::MAX)
        };
        groups.sort_by(|a, b| {
            (!a.active(), a.start().is_none(), a.start(), registration_order(a)).cmp(&(
                !b.active(),
                b.start().is_none(),
                b.start(),
                registration_order(b),
            ))
        });
        let preferred = std::mem::take(&mut self.ledger_sprints.preferred);
        let selected = groups
            .iter()
            .position(|group| preferred.iter().any(|member| group.includes(&member.store, member.uid)))
            .or_else(|| {
                groups
                    .iter()
                    .position(|group| (group.navigable() || keep_closed) && previous.iter().any(|(store, &uid)| group.includes(store, uid)))
            });
        if selected.is_none() {
            self.ledger_sprints.from_search = false;
        }
        self.ledger_sprints.selected = selected.or_else(|| groups.iter().position(Selection::navigable));
        self.ledger_sprints.stamp = stamp;
        self.ledger_sprints.groups = groups;
        self.ledger_sprints.projects = projects;
        self.reload_ledger_sprint_rows()?;
        self.append_sprint_status(failures);
        Ok(())
    }

    pub(super) fn cycle_ledger_sprint(&mut self, direction: isize) -> AppResult<()> {
        let navigable = self
            .ledger_sprints
            .groups
            .iter()
            .enumerate()
            .filter_map(|(index, group)| group.navigable().then_some(index))
            .collect::<Vec<_>>();
        if navigable.is_empty() {
            return Ok(());
        }
        let current = navigable.iter().position(|&index| Some(index) == self.ledger_sprints.selected);
        let next = match current {
            Some(index) if direction < 0 => index.checked_sub(1).unwrap_or(navigable.len() - 1),
            Some(index) => (index + 1) % navigable.len(),
            None if direction < 0 => navigable.len() - 1,
            None => 0,
        };
        self.ledger_sprints.selected = Some(navigable[next]);
        self.ledger_sprints.from_search = false;
        self.sprint_selected = 0;
        self.reload_ledger_sprint_rows()
    }

    pub(super) fn select_ledger_sprint_from_search(&mut self, value: &str, selected: usize) -> AppResult<()> {
        let index = self
            .ledger_sprints
            .search_indices(value.to_lowercase())
            .nth(selected)
            .map(|(index, _)| index);
        if let Some(index) = index {
            self.ledger_sprints.selected = Some(index);
            self.ledger_sprints.from_search = true;
            self.sprint_selected = 0;
            self.reload_ledger_sprint_rows()?;
        }
        Ok(())
    }

    pub(super) fn reload_ledger_sprint_rows(&mut self) -> AppResult<()> {
        let today = crate::clock::today()?;
        let chosen_issue = self.sprint_rows.get(self.sprint_selected).map(|issue| issue.key.clone());
        let chosen_plan = self.planning_sprint.get(self.planning_sprint_selected).map(|issue| issue.key.clone());
        let mut sprint_rows = Vec::new();
        let mut planned = Vec::new();
        let mut backlog = Vec::new();
        let mut parents = HashMap::new();
        let mut totals = BTreeMap::new();
        let mut failures = Vec::new();
        let mut averages = BTreeMap::new();
        let mut sprint_read = BTreeSet::new();
        let mut backlog_read = BTreeSet::new();
        let group = self.ledger_sprints.selected();
        if let Some(group) = group {
            for (name, &uid) in &group.members {
                let total = totals.entry(name.clone()).or_insert_with(Totals::default);
                let Some(side) = group.sides.iter().find(|side| &side.store == name) else {
                    continue;
                };
                let Some(store) = self.store_named(name) else { continue };
                let result = (|| -> AppResult<_> {
                    let sprint = store.sprint_by_row(side.sprint.row, true)?;
                    let plan = store.planning_sprint_issues(SprintAt::Row(side.sprint.row))?;
                    let velocity = store.velocity(&side.sprint.project, 6)?.average_last_3;
                    Ok((sprint.issues.unwrap_or_default(), plan, velocity))
                })();
                match result {
                    Ok((issues, plan, average)) => {
                        total.count = issues.iter().filter(|issue| issue.hierarchy == 0).count();
                        total.complete = issues.iter().filter(|issue| issue.hierarchy == 0 && issue.category == "done").count();
                        total.points = plan.iter().filter_map(|issue| issue.story_points).sum();
                        total.unestimated = plan.iter().filter(|issue| issue.story_points.is_none()).count();
                        total.velocity = average;
                        sprint_read.insert(name.clone());
                        let show_done = self.ledger_sprints.showing_done.contains(&SprintMember { store: name.clone(), uid });
                        sprint_rows.extend(
                            issues
                                .into_iter()
                                .filter(|issue| issue.hierarchy == 0 && (show_done || issue.category != "done"))
                                .map(|issue| qualifies(name, list_issue_from_view(issue, today))),
                        );
                        planned.extend(plan.into_iter().map(|issue| qualifies(name, issue)));
                    }
                    Err(error) => failures.push(format!("{name}: {}", error.render(false, self.lang))),
                }
            }
        }
        for entry in &self.ledgers.ledgers {
            let name = &entry.name;
            let Some(store) = self.store_named(name) else { continue };
            let Some(project) = self.ledger_sprints.project(name) else { continue };
            if self.planning_show_velocity {
                let average = match totals.get(name) {
                    Some(total) => total.velocity,
                    None => match store.velocity(project, 6) {
                        Ok(view) => view.average_last_3,
                        Err(error) => {
                            failures.push(format!("{name}: {}", error.render(false, self.lang)));
                            None
                        }
                    },
                };
                averages.insert(name.clone(), average);
            }
            match store
                .planning_backlog_issues(project)
                .and_then(|issues| Ok((issues, store.planning_parent_summaries(project)?)))
            {
                Ok((issues, summaries)) => {
                    backlog_read.insert(name.clone());
                    backlog.extend(issues.into_iter().map(|issue| qualifies(name, issue)));
                    parents.extend(summaries.into_iter().map(|(key, value)| (format!("{name}:{key}"), value)));
                }
                Err(error) => failures.push(format!("{name}: {}", error.render(false, self.lang))),
            }
        }
        let present_members = group.map(|group| &group.members);
        self.planning_sprint_marks.retain(|key| {
            split_row_key(key).0.is_some_and(|name| {
                present_members.is_some_and(|members| members.contains_key(name))
                    && (!sprint_read.contains(name) || planned.iter().any(|issue| &issue.key == key))
            })
        });
        self.planning_backlog_marks
            .retain(|key| split_row_key(key).0.is_some_and(|name| !backlog_read.contains(name)) || backlog.iter().any(|issue| &issue.key == key));
        self.ledger_sprints.totals = totals;
        self.ledger_sprints.averages = averages;
        self.sprint_rows = sprint_rows;
        self.sort_sprint_rows();
        self.sprint_selected = keep_cursor(&self.sprint_rows, chosen_issue.as_deref(), self.sprint_selected);
        self.planning_sprint = planned;
        self.planning_sprint_selected = keep_cursor(&self.planning_sprint, chosen_plan.as_deref(), self.planning_sprint_selected);
        self.planning_backlog.replace(backlog, parents, today, None);
        self.append_sprint_status(failures);
        Ok(())
    }

    pub(super) fn append_sprint_status(&mut self, lines: Vec<String>) {
        if !lines.is_empty() {
            self.status = Some(self.status.take().into_iter().chain(lines).collect::<Vec<_>>().join(" · "));
        }
    }

    pub(super) fn focus_issue_for_command(&mut self) -> AppResult<()> {
        if !self.all_stores {
            return Ok(());
        }
        let display_key = match self.screen {
            Screen::List => self.selected_row().map(|row| row.key.as_str()),
            Screen::Sprint => self.sprint_rows.get(self.sprint_selected).map(|issue| issue.key.as_str()),
            Screen::Planning => self.planning_selected_issue().map(|issue| issue.key.as_str()),
            _ => None,
        };
        if let Some(name) = display_key.and_then(|key| split_row_key(key).0).map(str::to_owned) {
            self.focus(&name)?;
        }
        Ok(())
    }

    pub(super) fn focus_issue_key(&mut self, display_key: &str) -> AppResult<String> {
        let (name, key) = split_row_key(display_key);
        if let Some(name) = name {
            self.focus(name)?;
        }
        Ok(key.to_owned())
    }
}

fn keep_cursor(issues: &[ListIssue], key: Option<&str>, cursor: usize) -> usize {
    key.and_then(|key| issues.iter().position(|issue| issue.key == key))
        .unwrap_or_else(|| cursor.min(issues.len().saturating_sub(1)))
}

impl App {
    pub(super) fn move_ledger_planning_issues(&mut self, to_backlog: bool, number: Option<i64>) -> AppResult<()> {
        use i18n::{LedgerSprintText as Text, ledger_sprint_text as text};

        let Some(group) = self.ledger_sprints.selected() else {
            self.status = Some(text(self.lang, Text::NoSprint));
            return Ok(());
        };
        if number.is_some_and(|number| group.sides.iter().all(|side| side.sprint.id != number)) {
            self.status = Some(i18n::tui_command_sprint_number(self.lang).to_owned());
            return Ok(());
        }
        let members = group.members.keys().cloned().collect::<BTreeSet<_>>();
        let targets = group
            .sides
            .iter()
            .map(|side| (side.store.clone(), side.sprint.row))
            .collect::<BTreeMap<_, _>>();
        let (back_cursor, sprint_cursor) = (self.planning_backlog.cursor(), self.planning_sprint_selected);
        let selected_key = if to_backlog {
            self.planning_sprint.get(sprint_cursor)
        } else {
            self.planning_backlog.selected_issue()
        }
        .map(|issue| issue.key.clone());
        let marks = if to_backlog {
            &self.planning_sprint_marks
        } else {
            &self.planning_backlog_marks
        };
        let keys = if number.is_some() {
            self.command_targets().into_iter().map(|(key, _)| key).collect()
        } else if marks.is_empty() {
            selected_key.iter().cloned().collect::<Vec<_>>()
        } else {
            marks.iter().cloned().collect()
        };
        if keys.is_empty() {
            self.command_unavailable();
            return Ok(());
        }
        let mut skipped = 0;
        let mut by_store = BTreeMap::<String, Vec<String>>::new();
        for display in &keys {
            if to_backlog && self.planning_sprint.iter().any(|issue| &issue.key == display && issue.category == "done") {
                self.planning_sprint_marks.remove(display);
                skipped += 1;
                continue;
            }
            if let (Some(name), key) = split_row_key(display) {
                by_store.entry(name.to_owned()).or_default().push(key.to_owned());
            }
        }
        let mut messages = Vec::new();
        let mut results = Vec::new();
        let mut failed = false;
        let mut moved_keys = BTreeSet::new();
        for (name, keys) in by_store {
            let Some(&row) = targets.get(&name) else {
                let reason = if members.contains(&name) { Text::Unavailable } else { Text::MissingSide };
                let message = format!("{name}: {}", text(self.lang, reason));
                results.push(message.clone());
                messages.push(message);
                failed = true;
                continue;
            };
            let result = self.focus(&name).and_then(|()| {
                if to_backlog {
                    self.store.remove_from_sprints(&keys, "tui")
                } else {
                    self.store.add_to_sprint_at(SprintAt::Row(row), &keys, "tui").map(|_| keys)
                }
            });
            match result {
                Ok(moved) => {
                    results.push(format!("{name}: {}", text(self.lang, Text::Moved(moved.len()))));
                    if let Some(warning) = self.after_write() {
                        let message = format!("{name}: {warning}");
                        results.push(message.clone());
                        messages.push(message);
                    }
                    for key in moved {
                        let key = format!("{name}:{key}");
                        self.planning_backlog_marks.remove(&key);
                        self.planning_sprint_marks.remove(&key);
                        moved_keys.insert(key);
                    }
                }
                Err(error) => {
                    let message = format!("{name}: {}", error.render(false, self.lang));
                    results.push(message.clone());
                    messages.push(message);
                    failed = true;
                }
            }
        }
        self.reload()?;
        if !moved_keys.is_empty() {
            let moved_selected = selected_key.filter(|key| moved_keys.contains(key));
            if to_backlog {
                self.planning_sprint_selected = sprint_cursor.min(self.planning_sprint.len().saturating_sub(1));
                let target = self
                    .planning_backlog
                    .matching()
                    .filter(|issue| moved_keys.contains(&issue.key))
                    .min_by_key(|issue| moved_selected.as_ref() != Some(&issue.key))
                    .map(|issue| issue.key.clone());
                if let Some(target) = target {
                    self.planning_backlog.select_issue(&target);
                }
            } else {
                self.planning_backlog
                    .set_cursor(back_cursor.min(self.planning_backlog.row_count().saturating_sub(1)));
                let target = moved_selected.as_ref().or_else(|| moved_keys.first());
                if let Some(index) = self.planning_sprint.iter().position(|issue| Some(&issue.key) == target) {
                    self.planning_sprint_selected = index;
                }
            }
        }
        let summary = text(self.lang, Text::Moved(moved_keys.len()));
        messages.insert(0, summary.clone());
        self.append_sprint_status(messages);
        let show_results = failed
            && self
                .status
                .as_deref()
                .is_some_and(|message| !crate::tui::ui::status_message_fits(self, message));
        results.insert(0, summary);
        if skipped > 0 {
            let message = i18n::planning_skipped_completed(self.lang, skipped);
            self.append_sprint_status(vec![message.clone()]);
            results.push(message);
        }
        if show_results {
            self.modal = Some(Modal::GroupSprint(sprint_group_dialog::Dialog::Retry(
                sprint_group_dialog::Retry::report(results),
            )));
        }
        Ok(())
    }

    pub(super) fn apply_issue_targets_by_ledger(
        &mut self,
        targets: Vec<(String, i64)>,
        mut write: impl FnMut(&mut Store, String, i64) -> AppResult<()>,
    ) -> AppResult<()> {
        let mut by_store = BTreeMap::<String, Vec<(String, i64)>>::new();
        for (key, version) in targets {
            if let (Some(name), key) = split_row_key(&key) {
                by_store.entry(name.to_owned()).or_default().push((key.to_owned(), version));
            }
        }
        let mut messages = Vec::new();
        for (name, targets) in by_store {
            match self
                .focus(&name)
                .and_then(|()| targets.into_iter().try_for_each(|(key, version)| write(&mut self.store, key, version)))
            {
                Ok(()) => {}
                Err(error) => messages.push(format!("{name}: {}", error.render(false, self.lang))),
            }
            if let Some(warning) = self.after_write() {
                messages.push(format!("{name}: {warning}"));
            }
            let notices = self.store.take_point_notices();
            self.show_point_notices(&notices);
        }
        self.reload()?;
        self.append_sprint_status(messages);
        Ok(())
    }
}

impl App {
    pub(super) fn active_sprint_project(&self) -> Option<&str> {
        if self.all_stores {
            self.ledger_sprints.project(self.active_store.as_deref()?)
        } else {
            self.selected_sprint().map(|sprint| sprint.project.as_str())
        }
    }

    pub(super) fn command_ledger_point_suggestions(&mut self) -> AppResult<()> {
        let mut by_store = BTreeMap::<String, Vec<String>>::new();
        for (display, _) in self.command_targets() {
            if let (Some(name), key) = split_row_key(&display) {
                by_store.entry(name.to_owned()).or_default().push(key.to_owned());
            }
        }
        if by_store.is_empty() {
            self.command_unavailable();
            return Ok(());
        }
        for name in by_store.keys() {
            let Some(database) = self.ledgers.database_of(name).map(Path::to_owned) else {
                continue;
            };
            if self.pending_points.contains_key(&database) {
                self.focus(name)?;
                if let Some(report) = self.pending_points.remove(&database) {
                    self.modal = Some(Modal::PointSuggestions(point_suggestions::Dialog::new(database, report)));
                }
                return Ok(());
            }
        }
        let mut messages = Vec::new();
        for (name, keys) in by_store {
            let Some(store) = self.store_named(&name) else { continue };
            match store.prepare_point_suggestions(&keys, None, self.lang) {
                Ok(plan) if plan.count() > 0 => self.points_queue.push_back((store.path().to_owned(), plan)),
                Ok(_) => {}
                Err(error) => messages.push(format!("{name}: {}", error.render(false, self.lang))),
            }
        }
        if let Some((database, plan)) = self.points_queue.pop_front() {
            self.points_job = Some(point_suggestions::Job::start(database, plan, self.lang));
        } else if messages.is_empty() {
            messages.push(i18n::point_suggest_empty(self.lang).to_owned());
        }
        self.append_sprint_status(messages);
        Ok(())
    }
}
