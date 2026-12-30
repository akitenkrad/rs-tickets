//! TUI forms and confirmation for the sprint-group coordinator.

use crate::i18n::{LedgerSprintText as Text, ledger_sprint_text as text};
use crate::store::ledger::{RegisteredStore, Registry};
use crate::store::sprint_groups::{
    CarryOver, CreateRequest, GroupResult, LinkedAction, LocalAction, LocalCarryOver, NextSprint, SprintGroups, SprintMember, Status, StoreProject,
};

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    New,
    Start,
    Edit,
    Complete,
    Delete,
    Link,
    Unlink,
}

enum Operation {
    Create(CreateRequest, BTreeMap<String, String>),
    Apply(SprintMember, LinkedAction),
    CompleteNew(SprintMember, NextSprint),
    ApplyLocal(SprintMember, LocalAction),
    LocalDelete(SprintMember),
    Link(SprintMember, LinkTarget, bool),
    Unlink(SprintMember),
}

impl Operation {
    fn source(&self) -> Option<&SprintMember> {
        match self {
            Self::Create(..) => None,
            Self::Apply(source, _)
            | Self::CompleteNew(source, _)
            | Self::ApplyLocal(source, _)
            | Self::LocalDelete(source)
            | Self::Link(source, ..)
            | Self::Unlink(source) => Some(source),
        }
    }
}

#[derive(Clone)]
enum LinkTarget {
    Existing(SprintMember),
    Create(StoreProject),
}

pub(crate) struct Retry {
    action: Option<(Command, Operation)>,
    form: Option<Box<Form>>,
    messages: Vec<String>,
    scroll: HelpScroll,
}

impl Retry {
    pub(super) fn report(messages: Vec<String>) -> Self {
        Self {
            action: None,
            form: None,
            messages,
            scroll: HelpScroll::default(),
        }
    }

    pub(crate) fn scroll(&self) -> &HelpScroll {
        &self.scroll
    }

    pub(crate) fn render(&self, lang: Lang) -> (String, Vec<String>) {
        let title = text(lang, if self.action.is_some() { Text::Retry } else { Text::CloseResult });
        let preview = self.action.as_ref().and_then(|(_, operation)| match operation {
            Operation::CompleteNew(_, next) => Some(next_group_label(lang, next)),
            _ => None,
        });
        (title, preview.into_iter().chain(self.messages.iter().cloned()).collect())
    }
}

pub(crate) enum Dialog {
    Form(Form),
    Choice(Choice),
    Delete(Delete),
    Retry(Retry),
}

struct FormLedger {
    name: String,
    project: Option<String>,
    original_goal: String,
    goal: String,
    enabled: bool,
    default_start: Option<Date>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Common(usize),
    Goal(usize),
    Ledger(usize),
}

pub(crate) struct Form {
    source: Option<SprintMember>,
    shared: [String; 3],
    initial: [String; 3],
    local: bool,
    ledgers: Vec<FormLedger>,
    field: Field,
}

impl Form {
    fn fields(&self) -> Vec<Field> {
        (0..3)
            .map(Field::Common)
            .chain(
                self.ledgers
                    .iter()
                    .enumerate()
                    .filter_map(|(i, ledger)| ledger.enabled.then_some(Field::Goal(i))),
            )
            .chain((0..self.ledgers.len()).filter(|_| self.source.is_none()).map(Field::Ledger))
            .collect()
    }

    fn key(&mut self, key: Key) {
        match key {
            Key::Tab | Key::BackTab | Key::Up | Key::Down => {
                let fields = self.fields();
                let index = fields.iter().position(|&field| field == self.field).unwrap_or(0);
                let delta = if matches!(key, Key::BackTab | Key::Up) { fields.len() - 1 } else { 1 };
                self.field = fields[(index + delta) % fields.len()];
            }
            Key::Char(' ') if matches!(self.field, Field::Ledger(_)) => {
                let Field::Ledger(index) = self.field else { unreachable!() };
                self.ledgers[index].enabled = !self.ledgers[index].enabled;
                if self.shared == self.initial
                    && let Some(start) = self
                        .ledgers
                        .iter()
                        .filter(|ledger| ledger.enabled)
                        .filter_map(|ledger| ledger.default_start)
                        .max()
                {
                    let (name, start, end) = default_sprint_fields(start);
                    self.initial = [name, start, end];
                    self.shared = self.initial.clone();
                }
            }
            _ => {
                let value = match self.field {
                    Field::Common(index) => &mut self.shared[index],
                    Field::Goal(index) => &mut self.ledgers[index].goal,
                    Field::Ledger(_) => return,
                };
                match key {
                    Key::Backspace => {
                        value.pop();
                    }
                    Key::Ctrl('u') => value.clear(),
                    Key::Char(character) => value.push(character),
                    _ => {}
                }
            }
        }
    }

    fn operation(&self) -> Operation {
        let goals: BTreeMap<_, _> = self
            .ledgers
            .iter()
            .filter(|ledger| ledger.enabled && ledger.goal != ledger.original_goal)
            .map(|ledger| (ledger.name.clone(), ledger.goal.clone()))
            .collect();
        let date = |index: usize| (!self.shared[index].trim().is_empty()).then(|| self.shared[index].trim().to_owned());
        if let Some(source) = &self.source {
            let changed = |index: usize| self.shared[index] != self.initial[index];
            let mut fields = EditSprintInput {
                name: changed(0).then(|| self.shared[0].clone()),
                start: changed(1).then(|| date(1)),
                end: changed(2).then(|| date(2)),
                goal: None,
            };
            if self.local {
                fields.goal = goals.get(&source.store).cloned();
                Operation::ApplyLocal(source.clone(), LocalAction::Edit(fields))
            } else {
                Operation::Apply(source.clone(), LinkedAction::EditSides { fields, goals })
            }
        } else {
            let stores = self
                .ledgers
                .iter()
                .filter(|ledger| ledger.enabled)
                .map(|ledger| StoreProject {
                    store: ledger.name.clone(),
                    project: ledger.project.clone(),
                })
                .collect();
            Operation::Create(
                CreateRequest {
                    stores,
                    name: Some(self.shared[0].clone()),
                    start: date(1),
                    end: date(2),
                },
                goals,
            )
        }
    }
}

enum ChoiceAction {
    Close,
    Scope(SprintMember, Command, bool),
    LinkLedger(SprintMember, String),
    LinkTarget(SprintMember, LinkTarget),
    Execute(Command, Operation),
}

pub(crate) struct Choice {
    title: String,
    detail: Vec<String>,
    options: Vec<(String, ChoiceAction)>,
    selected: usize,
    pub(crate) wrap: bool,
}

pub(crate) struct Delete {
    source: SprintMember,
    grouped: bool,
    ledgers: Vec<(String, String)>,
    enabled: BTreeSet<String>,
    cursor: usize,
}

impl Dialog {
    pub(crate) fn render(&self, lang: Lang) -> (String, Vec<String>, usize) {
        let labels = i18n::tui_labels(lang);
        match self {
            Self::Form(form) => {
                let editing = form.source.is_some();
                let title = if editing { labels.sprint_edit } else { labels.sprint_create };
                let fields = i18n::issue_labels(lang);
                let common = [labels.sprint_name, fields.start, fields.due];
                let field = |name: &str, value: &str, active: bool| format!("{} {name}  {value}", if active { ">" } else { " " });
                let mut lines = if form.local { Vec::new() } else { vec![text(lang, Text::SharedFields)] };
                lines.extend(
                    common
                        .iter()
                        .enumerate()
                        .map(|(index, name)| field(name, &form.shared[index], form.field == Field::Common(index))),
                );
                lines.extend(
                    form.ledgers
                        .iter()
                        .enumerate()
                        .filter(|(_, ledger)| ledger.enabled)
                        .map(|(index, ledger)| field(&text(lang, Text::Goal(&ledger.name)), &ledger.goal, form.field == Field::Goal(index))),
                );
                if !editing {
                    lines.push(text(lang, Text::ChooseLedgers));
                    lines.extend(form.ledgers.iter().enumerate().map(|(index, ledger)| {
                        field(
                            if ledger.enabled { "[x]" } else { "[ ]" },
                            &ledger.name,
                            form.field == Field::Ledger(index),
                        )
                    }));
                }
                let cursor = lines.iter().position(|line| line.starts_with('>')).unwrap_or(0);
                lines.push(if editing { labels.edit_hint } else { labels.create_hint }.to_owned());
                (title.to_owned(), lines, cursor)
            }
            Self::Choice(choice) => (
                choice.title.clone(),
                choice
                    .detail
                    .iter()
                    .cloned()
                    .chain(
                        choice
                            .options
                            .iter()
                            .enumerate()
                            .map(|(index, (label, _))| format!("{} {label}", if index == choice.selected { ">" } else { " " })),
                    )
                    .collect(),
                choice.detail.len() + choice.selected,
            ),
            Self::Delete(delete) => {
                let lines = std::iter::once(text(lang, Text::DeleteChoose))
                    .chain(delete.ledgers.iter().enumerate().map(|(index, (name, label))| {
                        format!(
                            "{} [{}] {label}",
                            if index == delete.cursor { ">" } else { " " },
                            if delete.enabled.contains(name) { 'x' } else { ' ' }
                        )
                    }))
                    .collect();
                (labels.sprint_delete.to_owned(), lines, delete.cursor + 1)
            }
            Self::Retry(_) => unreachable!("result dialog has a scrollable body"),
        }
    }
}

impl App {
    fn group_registry(&self) -> Option<Registry> {
        Some(Registry {
            file: self.ledgers.registry_file.clone()?,
            default: self.ledgers.default.clone(),
            stores: self
                .ledgers
                .ledgers
                .iter()
                .filter_map(|entry| {
                    let path = entry.database.parent()?.parent()?.to_owned();
                    Some(RegisteredStore {
                        name: entry.name.clone(),
                        path,
                    })
                })
                .collect(),
        })
    }

    fn selected_member(&self) -> AppResult<Option<SprintMember>> {
        if self.all_stores {
            return Ok(self.ledger_sprint_view().and_then(ledger_sprints::View::selected).and_then(|group| {
                let side = group.sides.first()?;
                Some(SprintMember {
                    store: side.store.clone(),
                    uid: group.members[&side.store],
                })
            }));
        }
        let (Some(store), Some(row)) = (&self.active_store, self.selected_sprint_row) else {
            return Ok(None);
        };
        Ok(Some(SprintMember {
            store: store.clone(),
            uid: self.store.sprint_uid_at(SprintAt::Row(row))?,
        }))
    }

    fn read_sprint_side(&self, name: &str, uid: crate::sync::EntityUid) -> AppResult<SprintData> {
        match self.store_named(name) {
            Some(store) => Ok(store.sprint_by_uid(uid)?.sprint),
            None => Ok(self.open_ledger_store(name)?.sprint_by_uid(uid)?.sprint),
        }
    }

    pub(super) fn command_group_sprint(&mut self, command: Command) -> AppResult<()> {
        let source = self.selected_member()?;
        if command == Command::New && !self.all_stores {
            return self.open_local_sprint_new();
        }
        let memberships = self.read_sprint_memberships()?;
        let members = source
            .as_ref()
            .and_then(|source| memberships.iter().find(|members| members.get(&source.store) == Some(&source.uid)));
        if self
            .group_retry
            .as_ref()
            .and_then(|retry| retry.action.as_ref())
            .is_some_and(|(pending, operation)| {
                *pending == command
                    && operation.source().is_none_or(|previous| {
                        source.as_ref() == Some(previous) || members.is_some_and(|members| members.get(&previous.store) == Some(&previous.uid))
                    })
            })
        {
            let retry = self.group_retry.take().expect("matched retry");
            self.modal = Some(Modal::GroupSprint(Dialog::Retry(retry)));
            return Ok(());
        }
        if command == Command::New {
            return self.open_group_create();
        }
        let Some(source) = source else {
            return self.run_local_sprint_command(command, None);
        };
        match command {
            Command::New => unreachable!(),
            Command::Link => self.open_link_ledger(source, members),
            Command::Unlink if members.is_some() => {
                self.confirm_group_action(text(self.lang, Text::UnlinkConfirm), command, Operation::Unlink(source), Vec::new());
                Ok(())
            }
            Command::Unlink => Err(AppError::Invalid(i18n::sprint_group_message(
                self.lang,
                i18n::SprintGroupMessage::NoGroup,
            ))),
            _ if members.is_some() && !self.all_stores => {
                self.open_group_choice(
                    text(self.lang, Text::ChooseScope),
                    vec![
                        (text(self.lang, Text::WholeGroup), ChoiceAction::Scope(source.clone(), command, true)),
                        (text(self.lang, Text::ThisLedger), ChoiceAction::Scope(source, command, false)),
                    ],
                );
                Ok(())
            }
            _ if let Some(members) = members => self.open_group_operation(command, source, members),
            Command::Delete if self.all_stores => {
                let sides = BTreeMap::from([(source.store.clone(), source.uid)]);
                self.open_delete_ledgers(source, &sides, false);
                Ok(())
            }
            _ => self.run_local_sprint_command(command, Some(source)),
        }
    }

    fn open_group_create(&mut self) -> AppResult<()> {
        let today = crate::clock::today()?;
        let mut start = today;
        let ledgers = self
            .ledgers
            .ledgers
            .iter()
            .map(|entry| {
                let project = self.ledger_sprints.project(&entry.name).map(str::to_owned);
                let default_start = self
                    .store_named(&entry.name)
                    .and_then(|store| store.default_sprint_start(project.as_deref()?, today).ok());
                if let Some(one) = default_start {
                    start = start.max(one);
                }
                FormLedger {
                    name: entry.name.clone(),
                    project,
                    original_goal: String::new(),
                    goal: String::new(),
                    enabled: true,
                    default_start,
                }
            })
            .collect::<Vec<_>>();
        if ledgers.is_empty() {
            self.command_unavailable();
            return Ok(());
        }
        let (name, start, end) = default_sprint_fields(start);
        let initial = [name, start, end];
        self.modal = Some(Modal::GroupSprint(Dialog::Form(Form {
            source: None,
            shared: initial.clone(),
            initial,
            ledgers,
            local: false,
            field: Field::Common(0),
        })));
        Ok(())
    }

    fn open_group_operation(&mut self, command: Command, source: SprintMember, members: &BTreeMap<String, crate::sync::EntityUid>) -> AppResult<()> {
        match command {
            Command::Start => self.execute_group_operation(command, Operation::Apply(source, LinkedAction::Start), None),
            Command::Edit => self.open_group_edit(source, members, false),
            Command::Complete => self.open_group_completion(source),
            Command::Delete => {
                self.open_delete_ledgers(source, members, true);
                Ok(())
            }
            _ => unreachable!(),
        }
    }

    fn open_group_completion(&mut self, source: SprintMember) -> AppResult<()> {
        let labels = i18n::tui_labels(self.lang);
        let action = |target| ChoiceAction::Execute(Command::Complete, Operation::Apply(source.clone(), LinkedAction::Complete(target)));
        let Some(registry) = self.group_registry() else {
            self.ledger_unavailable();
            return Ok(());
        };
        let mut options = Vec::new();
        match SprintGroups::open(registry.clone(), self.lang).and_then(|groups| groups.preview_next(&source)) {
            Ok(next) => options.push((
                next_group_label(self.lang, &next),
                ChoiceAction::Execute(Command::Complete, Operation::CompleteNew(source.clone(), next)),
            )),
            Err(error) => self.report_error(&error),
        }
        options.push((labels.backlog.to_owned(), action(CarryOver::Backlog)));
        match SprintGroups::carry_over_choices(&registry, &source, self.lang) {
            Ok(choices) => options.extend(choices.into_iter().map(|(member, sprint)| {
                let name = sprint_choice_label(&sprint);
                let label = text(self.lang, Text::CarryToGroup(&name, sprint.start.as_deref(), sprint.end.as_deref()));
                (label, action(CarryOver::Member(member)))
            })),
            Err(error) => self.report_error(&error),
        }
        self.modal = Some(Modal::GroupSprint(Dialog::Choice(Choice {
            title: labels.carry_over.to_owned(),
            detail: Vec::new(),
            options,
            selected: 0,
            wrap: true,
        })));
        Ok(())
    }

    fn open_group_edit(&mut self, source: SprintMember, members: &BTreeMap<String, crate::sync::EntityUid>, local: bool) -> AppResult<()> {
        let sprint = self.read_sprint_side(&source.store, source.uid)?;
        let initial = [sprint.name, sprint.start.unwrap_or_default(), sprint.end.unwrap_or_default()];
        let mut ledgers = Vec::new();
        let mut failures = Vec::new();
        for (name, &uid) in members {
            match self.read_sprint_side(name, uid) {
                Ok(sprint) => ledgers.push(FormLedger {
                    name: name.clone(),
                    project: None,
                    original_goal: sprint.goal.clone(),
                    goal: sprint.goal,
                    enabled: true,
                    default_start: None,
                }),
                Err(error) => failures.push(format!("{name}: {}", error.render(false, self.lang))),
            }
        }
        self.append_sprint_status(failures);
        self.modal = Some(Modal::GroupSprint(Dialog::Form(Form {
            source: Some(source),
            shared: initial.clone(),
            initial,
            ledgers,
            local,
            field: Field::Common(0),
        })));
        Ok(())
    }

    fn open_local_group_completion(&mut self, source: SprintMember) -> AppResult<()> {
        let store = self.store_named(&source.store).ok_or_else(|| AppError::NotFound(source.store.clone()))?;
        let sprint = store.sprint_by_uid(source.uid)?.sprint;
        let sprints = store.sprints(&sprint.project, &[])?.sprints;
        let options = local_completion_choices(self.lang, &sprint, &sprints)
            .into_iter()
            .map(|(label, target)| {
                let carry = match target {
                    SprintTarget::Backlog => LocalCarryOver::Backlog,
                    SprintTarget::NewSprint => LocalCarryOver::New,
                    SprintTarget::Sprint(row) => LocalCarryOver::Sprint(store.sprint_uid_at(SprintAt::Row(row))?),
                };
                Ok((
                    label,
                    ChoiceAction::Execute(Command::Complete, Operation::ApplyLocal(source.clone(), LocalAction::Complete(carry))),
                ))
            })
            .collect::<AppResult<_>>()?;
        self.open_group_choice(i18n::tui_labels(self.lang).carry_over.to_owned(), options);
        Ok(())
    }

    fn open_delete_ledgers(&mut self, source: SprintMember, members: &BTreeMap<String, crate::sync::EntityUid>, grouped: bool) {
        let ledgers = members
            .iter()
            .map(|(name, &uid)| {
                let read = |store: &Store| {
                    store
                        .sprint_by_uid(uid)
                        .and_then(|view| store.sprint_issue_count_at(SprintAt::Row(view.sprint.row)))
                };
                let count = match self.store_named(name) {
                    Some(store) => read(store),
                    None => self.open_ledger_store(name).and_then(|store| read(&store)),
                };
                let label = match count {
                    Ok(count) => format!("{name} · {count} {}", i18n::tui_labels(self.lang).issues),
                    Err(error) => format!("{name} · {}", error.render(false, self.lang)),
                };
                (name.clone(), label)
            })
            .collect();
        self.modal = Some(Modal::GroupSprint(Dialog::Delete(Delete {
            source,
            grouped,
            ledgers,
            enabled: BTreeSet::new(),
            cursor: 0,
        })));
    }

    fn open_link_ledger(&mut self, source: SprintMember, members: Option<&BTreeMap<String, crate::sync::EntityUid>>) -> AppResult<()> {
        let ledgers = self
            .ledgers
            .ledgers
            .iter()
            .filter(|entry| entry.name != source.store && members.is_none_or(|members| !members.contains_key(&entry.name)))
            .map(|entry| entry.name.clone())
            .collect::<Vec<_>>();
        match ledgers.as_slice() {
            [] => self.status = Some(text(self.lang, Text::NoLinkTarget)),
            [name] => return self.open_link_target(source, name),
            _ => self.open_group_choice(
                text(self.lang, Text::Link),
                ledgers
                    .into_iter()
                    .map(|name| (name.clone(), ChoiceAction::LinkLedger(source.clone(), name)))
                    .collect(),
            ),
        }
        Ok(())
    }

    fn open_link_target(&mut self, source: SprintMember, name: &str) -> AppResult<()> {
        let Some(registry) = self.group_registry() else {
            self.ledger_unavailable();
            return Ok(());
        };
        let choices = SprintGroups::link_choices(&registry, &source, name, self.lang)?;
        let mut options = choices
            .sprints
            .into_iter()
            .map(|(member, sprint)| {
                let label = format!("{name}:{}", sprint_choice_label(&sprint));
                (label, ChoiceAction::LinkTarget(source.clone(), LinkTarget::Existing(member)))
            })
            .collect::<Vec<_>>();
        if options.is_empty() {
            for spec in choices.projects {
                let label = format!(
                    "{} · {name}:{}",
                    text(self.lang, Text::LinkCreate),
                    spec.project.as_deref().unwrap_or_default()
                );
                options.push((label, ChoiceAction::LinkTarget(source.clone(), LinkTarget::Create(spec))));
            }
        }
        if options.is_empty() {
            self.status = Some(text(self.lang, Text::NoLinkTarget));
        } else {
            self.open_group_choice(text(self.lang, Text::Link), options);
        }
        Ok(())
    }

    fn open_group_choice(&mut self, title: String, options: Vec<(String, ChoiceAction)>) {
        self.modal = Some(Modal::GroupSprint(Dialog::Choice(Choice {
            title,
            detail: Vec::new(),
            options,
            selected: 0,
            wrap: false,
        })));
    }

    fn confirm_group_action(&mut self, title: String, command: Command, operation: Operation, detail: Vec<String>) {
        let options = vec![
            (text(self.lang, Text::Cancel), ChoiceAction::Close),
            (text(self.lang, Text::Confirm), ChoiceAction::Execute(command, operation)),
        ];
        self.modal = Some(Modal::GroupSprint(Dialog::Choice(Choice {
            title,
            detail,
            options,
            selected: 0,
            wrap: false,
        })));
    }

    pub(super) fn handle_group_dialog(&mut self, mut dialog: Dialog, key: Key) -> AppResult<()> {
        if key == Key::Esc {
            if let Dialog::Retry(mut retry) = dialog {
                if let Some(form) = retry.form.take() {
                    self.modal = Some(Modal::GroupSprint(Dialog::Form(*form)));
                } else if retry.action.is_some() {
                    retry.scroll = HelpScroll::default();
                    self.group_retry = Some(retry);
                }
            }
            return Ok(());
        }
        if key == Key::Enter {
            match dialog {
                Dialog::Form(form) => {
                    let command = if form.source.is_some() { Command::Edit } else { Command::New };
                    let operation = form.operation();
                    if matches!(&operation, Operation::Create(request, _) if request.stores.is_empty()) {
                        self.status = Some(text(self.lang, Text::NoDeleteTarget));
                        self.modal = Some(Modal::GroupSprint(Dialog::Form(form)));
                        return Ok(());
                    }
                    return self.execute_group_operation(command, operation, Some(form));
                }
                Dialog::Retry(Retry {
                    action: Some((command, operation)),
                    form,
                    ..
                }) => {
                    return self.execute_group_operation(command, operation, form.map(|form| *form));
                }
                _ => {}
            }
        }
        match &mut dialog {
            Dialog::Form(form) => form.key(key),
            Dialog::Choice(choice) if key == Key::Enter => {
                let (_, action) = choice.options.remove(choice.selected);
                return self.choose_group_action(action);
            }
            Dialog::Choice(choice) => {
                if let Some(step) = self.movement(key) {
                    choice.selected = moved(choice.selected, step, choice.options.len());
                }
            }
            Dialog::Delete(delete) if key == Key::Enter => {
                if delete.enabled.is_empty() {
                    self.status = Some(text(self.lang, Text::NoDeleteTarget));
                } else {
                    let detail = delete
                        .ledgers
                        .iter()
                        .filter(|(name, _)| delete.enabled.contains(name))
                        .map(|(_, label)| label.clone())
                        .collect();
                    let operation = if delete.grouped {
                        Operation::Apply(delete.source.clone(), LinkedAction::DeleteSides(delete.enabled.clone()))
                    } else {
                        Operation::LocalDelete(delete.source.clone())
                    };
                    self.confirm_group_action(i18n::tui_labels(self.lang).sprint_delete.to_owned(), Command::Delete, operation, detail);
                    return Ok(());
                }
            }
            Dialog::Delete(delete) => {
                if key == Key::Char(' ') {
                    let name = &delete.ledgers[delete.cursor].0;
                    if !delete.enabled.remove(name) {
                        delete.enabled.insert(name.clone());
                    }
                } else if let Some(step) = self.movement(key) {
                    delete.cursor = moved(delete.cursor, step, delete.ledgers.len());
                }
            }
            Dialog::Retry(retry) => {
                if let Some(step) = self.movement(key) {
                    retry.scroll.move_by(step);
                }
            }
        }
        self.modal = Some(Modal::GroupSprint(dialog));
        Ok(())
    }

    fn choose_group_action(&mut self, action: ChoiceAction) -> AppResult<()> {
        match action {
            ChoiceAction::Close => Ok(()),
            ChoiceAction::Execute(command, operation) => self.execute_group_operation(command, operation, None),
            ChoiceAction::Scope(source, Command::Start, false) => {
                let action = LinkedAction::StartSide(source.store.clone());
                self.execute_group_operation(Command::Start, Operation::Apply(source, action), None)
            }
            ChoiceAction::Scope(source, Command::Delete, false) => {
                let sides = BTreeMap::from([(source.store.clone(), source.uid)]);
                self.open_delete_ledgers(source, &sides, true);
                Ok(())
            }
            ChoiceAction::Scope(source, Command::Edit, false) => {
                let sides = BTreeMap::from([(source.store.clone(), source.uid)]);
                self.open_group_edit(source, &sides, true)
            }
            ChoiceAction::Scope(source, Command::Complete, false) => self.open_local_group_completion(source),
            ChoiceAction::Scope(_, _, false) => unreachable!(),
            ChoiceAction::Scope(source, command, true) => {
                let groups = self.read_sprint_memberships()?;
                let members = groups
                    .iter()
                    .find(|group| group.get(&source.store) == Some(&source.uid))
                    .ok_or_else(|| AppError::Invalid(i18n::sprint_group_message(self.lang, i18n::SprintGroupMessage::NoGroup)))?;
                self.open_group_operation(command, source, members)
            }
            ChoiceAction::LinkLedger(source, name) => self.open_link_target(source, &name),
            ChoiceAction::LinkTarget(source, target) => {
                let sprint = self.read_sprint_side(&source.store, source.uid)?;
                let label = match &target {
                    LinkTarget::Existing(member) => format!("{}:{}", member.store, self.read_sprint_side(&member.store, member.uid)?.name),
                    LinkTarget::Create(spec) => format!("{} · {}", spec.store, text(self.lang, Text::LinkCreate)),
                };
                self.confirm_group_action(
                    text(self.lang, Text::LinkConfirm),
                    Command::Link,
                    Operation::Link(source.clone(), target, sprint.state == "active"),
                    vec![format!("{}:{}", source.store, sprint.name), label],
                );
                Ok(())
            }
        }
    }

    fn run_local_sprint_command(&mut self, command: Command, target: Option<SprintMember>) -> AppResult<()> {
        if matches!(command, Command::Link | Command::Unlink) {
            self.command_unavailable();
            return Ok(());
        }
        let sprint = if let Some(target) = target {
            self.focus(&target.store)?;
            Some(self.store.sprint_by_uid(target.uid)?.sprint)
        } else if !self.all_stores {
            self.selected_sprint().cloned()
        } else {
            None
        };
        let Some(sprint) = sprint else {
            if self.all_stores || command == Command::Start {
                self.command_unavailable();
            }
            return Ok(());
        };
        match command {
            Command::Start => {
                let result = self.store.start_sprint_at(SprintAt::Row(sprint.row), "tui").map(|_| ());
                self.finish_write(result)
            }
            Command::Edit => {
                self.open_sprint_edit(&sprint);
                Ok(())
            }
            Command::Complete => {
                let sprints = self.store.sprints(&sprint.project, &[])?.sprints;
                self.open_sprint_complete(&sprint, &sprints);
                Ok(())
            }
            Command::Delete => self.open_sprint_delete(&sprint),
            _ => unreachable!(),
        }
    }

    fn execute_group_operation(&mut self, command: Command, operation: Operation, form: Option<Form>) -> AppResult<()> {
        let local = match &operation {
            Operation::Create(request, goals) if request.stores.len() == 1 => {
                let spec = &request.stores[0];
                let result = self.focus(&spec.store).and_then(|()| {
                    crate::store::git_sync::fetch_before_create(&mut self.store);
                    self.store.create_sprint(
                        CreateSprintInput {
                            project: spec.project.clone().ok_or_else(|| AppError::NotFound("project".to_owned()))?,
                            name: request.name.clone(),
                            start: request.start.clone(),
                            end: request.end.clone(),
                            goal: goals.get(&spec.store).cloned(),
                        },
                        "tui",
                    )
                });
                if let Ok(view) = &result {
                    let uid = self.store.sprint_uid_at(SprintAt::Row(view.sprint.row))?;
                    self.ledger_sprints.prefer(vec![SprintMember {
                        store: spec.store.clone(),
                        uid,
                    }]);
                }
                Some((&spec.store, result.map(|_| ())))
            }
            Operation::LocalDelete(source) => {
                let result = self.focus(&source.store).and_then(|()| {
                    let sprint = self.store.sprint_by_uid(source.uid)?.sprint;
                    self.store.delete_sprint_at(SprintAt::Row(sprint.row), "tui").map(|_| ())
                });
                Some((&source.store, result))
            }
            _ => None,
        };
        if let Some((ledger, result)) = local {
            return match result {
                Ok(()) => self.finish_write(Ok(())),
                Err(error) => {
                    let message = format!("{ledger}: {}", error.render(false, self.lang));
                    self.append_sprint_status(vec![message.clone()]);
                    self.show_group_retry(command, operation, form, vec![message]);
                    Ok(())
                }
            };
        }
        let Some(registry) = self.group_registry() else {
            self.ledger_unavailable();
            return Ok(());
        };
        let mut warnings = Vec::new();
        let result = (|| {
            let mut groups = SprintGroups::open(registry, self.lang)?;
            let finish = |name: &str, store: &mut Store| {
                let Some(database) = self.ledgers.database_of(name) else { return };
                if let Some(warning) = after_store_write(
                    store,
                    database,
                    Some(name),
                    self.lang,
                    &mut *self.sync_launcher,
                    &mut self.last_sync_launch,
                ) {
                    warnings.push(format!("{name}: {warning}"));
                }
            };
            let report = match &operation {
                Operation::CompleteNew(source, next) => return groups.complete_previewed(source, next, "tui", finish),
                Operation::Create(request, goals) => groups.create_with_goals(request.clone(), goals, "tui", finish),
                Operation::Apply(source, action) => groups.apply_member(source, action.clone(), "tui", finish),
                Operation::ApplyLocal(source, action) => groups.apply_local(source, action.clone(), "tui", finish),
                Operation::Link(source, LinkTarget::Create(target), _) => groups.link_create_member(source, target.clone(), "tui", finish),
                Operation::Link(source, LinkTarget::Existing(target), _) => groups.link_members(source, target),
                Operation::Unlink(source) => groups.unlink_group(source),
                Operation::LocalDelete(_) => unreachable!(),
            }?;
            Ok(Some(report))
        })();
        let report = match result {
            Ok(Some(report)) => report,
            Ok(None) => {
                let source = operation.source().expect("completion has a source");
                self.reload()?;
                if self
                    .read_sprint_memberships()?
                    .iter()
                    .any(|members| members.get(&source.store) == Some(&source.uid))
                {
                    self.open_group_completion(source.clone())?;
                }
                self.append_sprint_status(vec![text(self.lang, Text::CarryOverChanged)]);
                return Ok(());
            }
            Err(error) => {
                let message = error.render(false, self.lang);
                self.status = Some(message.clone());
                self.show_group_retry(command, operation, form, vec![message]);
                return Ok(());
            }
        };
        let mut messages = group_messages(self.lang, &report);
        messages.extend(warnings);
        let failed = report.failed();
        let started = !report.members.is_empty() || report.results.iter().any(|side| side.status == Status::Applied);
        if self.all_stores && matches!(operation, Operation::Create(..)) {
            self.ledger_sprints.prefer(report.members);
        }
        self.reload()?;
        self.read_sync_glance(Instant::now());
        self.append_sprint_status(messages.clone());
        if failed {
            self.show_group_retry(command, operation, form.filter(|_| !started), messages);
        } else if let Operation::Link(source, target, true) = operation {
            let name = match target {
                LinkTarget::Existing(member) => member.store,
                LinkTarget::Create(spec) => spec.store,
            };
            self.confirm_group_action(
                text(self.lang, Text::LinkStart),
                Command::Start,
                Operation::Apply(source, LinkedAction::StartSide(name)),
                Vec::new(),
            );
        }
        Ok(())
    }

    fn show_group_retry(&mut self, command: Command, operation: Operation, form: Option<Form>, messages: Vec<String>) {
        let mut retry = Retry::report(messages);
        retry.action = Some((command, operation));
        retry.form = form.map(Box::new);
        self.modal = Some(Modal::GroupSprint(Dialog::Retry(retry)));
    }

    pub(super) fn open_local_sprint_new(&mut self) -> AppResult<()> {
        let start = self.store.default_sprint_start(&self.current_project()?, crate::clock::today()?)?;
        let (name, start, end) = default_sprint_fields(start);
        self.modal = Some(Modal::SprintCreate {
            editing: None,
            name,
            start,
            end,
            goal: String::new(),
            field: SprintCreateField::Name,
        });
        Ok(())
    }
}

fn next_group_label(lang: Lang, next: &NextSprint) -> String {
    let (name, start, end) = next.period();
    text(lang, Text::CarryToNewGroup(name, start, end))
}

fn group_messages(lang: Lang, report: &GroupResult) -> Vec<String> {
    report
        .results
        .iter()
        .map(|side| {
            let result = side
                .reason
                .clone()
                .unwrap_or_else(|| text(lang, if side.status == Status::Already { Text::Already } else { Text::Applied }));
            format!("{}: {result}", side.store)
        })
        .chain(report.reason.iter().cloned())
        .collect()
}
