//! Command-line arguments and rendering for sprint groups.

use crate::cli::{Command, SprintCommand, SprintEditArgs};
use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang, SprintGroupMessage as Message, sprint_group_message as message};
use crate::output;
use crate::store::Store;
use crate::store::ledger;
use crate::store::sprint_groups::{
    CarryOver, CreateRequest, GroupResult, GroupsReport, LinkedAction, SprintGroups, SprintId, SprintSummary, Status, StoreProject,
};
use crate::store::sprints::EditSprintInput;

pub fn wants_sprint_group(command: &SprintCommand) -> bool {
    match command {
        SprintCommand::Create { stores, .. } => !stores.is_empty(),
        SprintCommand::Start { linked, .. }
        | SprintCommand::Edit(SprintEditArgs { linked, .. })
        | SprintCommand::Complete { linked, .. }
        | SprintCommand::Delete { linked, .. } => *linked,
        SprintCommand::Link { .. } | SprintCommand::Unlink { .. } | SprintCommand::Groups { .. } => true,
        _ => false,
    }
}

pub(super) fn local_mutation_id(command: &Command) -> Option<i64> {
    let Command::Sprint(arguments) = command else { return None };
    match &arguments.command {
        SprintCommand::Start { id, linked: false }
        | SprintCommand::Edit(SprintEditArgs { id, linked: false, .. })
        | SprintCommand::Complete { id, linked: false, .. }
        | SprintCommand::Delete {
            id,
            linked: false,
            yes: true,
        } => id.parse().ok(),
        _ => None,
    }
}

pub(super) fn single_number(id: &str, lang: Lang) -> AppResult<i64> {
    id.parse().map_err(|_| invalid(lang, Message::BadNumber(id)))
}

pub(super) fn edit_input(arguments: SprintEditArgs) -> EditSprintInput {
    EditSprintInput {
        name: arguments.name,
        start: if arguments.clear_start { Some(None) } else { arguments.start.map(Some) },
        end: if arguments.clear_end { Some(None) } else { arguments.end.map(Some) },
        goal: arguments.goal,
    }
}

pub fn execute_group(
    command: SprintCommand,
    explicit_selector: bool,
    actor: &str,
    json: bool,
    lang: Lang,
    finish: impl FnMut(&str, &mut Store),
) -> AppResult<(String, bool)> {
    if explicit_selector {
        return Err(invalid(lang, Message::ConflictingSelectors));
    }
    let registry = ledger::read_registry()?;
    if let SprintCommand::Groups { all } = command {
        let report = SprintGroups::list(&registry, all, lang)?;
        let text = if json { output::json_line(&report)? } else { render_list(report, lang) };
        return Ok((text, false));
    }
    let mut groups = SprintGroups::open(registry, lang)?;
    let report = match command {
        SprintCommand::Create {
            stores,
            name,
            start,
            end,
            goal,
            ..
        } => {
            if goal.is_some() {
                return Err(invalid(lang, Message::LocalGoal));
            }
            let stores = stores.iter().map(|spec| store_project(spec, lang)).collect::<AppResult<_>>()?;
            groups.create(CreateRequest { stores, name, start, end }, actor, finish)?
        }
        SprintCommand::Link { source, target, create } => {
            let source = reference(&source, lang)?;
            if let Some(create) = create {
                groups.link_create(&source, store_project(&create, lang)?, actor, finish)?
            } else {
                groups.link(&source, &reference(&target.expect("target is required"), lang)?)?
            }
        }
        SprintCommand::Unlink { sprint, force } => groups.unlink(&reference(&sprint, lang)?, force)?,
        SprintCommand::Start { id, .. } => groups.apply(&reference(&id, lang)?, LinkedAction::Start, actor, finish)?,
        SprintCommand::Edit(arguments) => {
            if arguments.goal.is_some() {
                return Err(invalid(lang, Message::LocalGoal));
            }
            let source = reference(&arguments.id, lang)?;
            groups.apply(&source, LinkedAction::Edit(edit_input(arguments)), actor, finish)?
        }
        SprintCommand::Complete { id, carry_over, .. } => {
            let source = reference(&id, lang)?;
            let carry = match carry_over.as_str() {
                "new" => CarryOver::New,
                "backlog" => CarryOver::Backlog,
                value if value.contains(':') => CarryOver::Group(reference(value, lang)?),
                value => CarryOver::Group(SprintId {
                    store: source.store.clone(),
                    number: value.parse().map_err(|_| invalid(lang, Message::CarryOverRef))?,
                }),
            };
            groups.apply(&source, LinkedAction::Complete(carry), actor, finish)?
        }
        SprintCommand::Delete { id, yes, .. } => groups.apply(&reference(&id, lang)?, LinkedAction::Delete { yes }, actor, finish)?,
        _ => return Err(AppError::Internal("expected a sprint group command".to_owned())),
    };
    let failed = report.failed();
    let text = if json {
        output::json_line(&report)?
    } else {
        render_result(report, lang)
    };
    Ok((text, failed))
}

fn reference(value: &str, lang: Lang) -> AppResult<SprintId> {
    let (store, number) = value.split_once(':').ok_or_else(|| invalid(lang, Message::SprintReferenceRequired))?;
    ledger::validate_name(store).map_err(|_| invalid(lang, Message::BadReference(value)))?;
    let number = number
        .parse::<i64>()
        .ok()
        .filter(|number| *number > 0)
        .ok_or_else(|| invalid(lang, Message::BadReference(value)))?;
    Ok(SprintId {
        store: store.to_owned(),
        number,
    })
}

fn store_project(value: &str, lang: Lang) -> AppResult<StoreProject> {
    let (store, project) = value.split_once(':').map_or((value, None), |(store, project)| (store, Some(project)));
    if ledger::validate_name(store).is_err() || project.is_some_and(|project| project.is_empty() || project.contains(':')) {
        return Err(invalid(lang, Message::BadStoreProject(value)));
    }
    Ok(StoreProject {
        store: store.to_owned(),
        project: project.map(str::to_owned),
    })
}

fn invalid(lang: Lang, detail: Message<'_>) -> AppError {
    AppError::Invalid(message(lang, detail))
}

fn sprint_line(lang: Lang, store: &str, sprint: Option<&SprintSummary>) -> String {
    let Some(sprint) = sprint else { return store.to_owned() };
    let number = sprint.provisional_id.clone().unwrap_or_else(|| sprint.id.to_string());
    let start = sprint.start.as_deref().unwrap_or("—");
    let end = sprint.end.as_deref().unwrap_or("—");
    let state = i18n::sprint_state(lang, &sprint.state);
    format!("{store}:{number}  {}  {start} → {end}  {state}", sprint.name)
}

fn render_result(report: GroupResult, lang: Lang) -> String {
    let mut lines = Vec::new();
    if report.mismatch {
        lines.push(message(lang, Message::Mismatch));
    }
    for side in report.results {
        let sprint = sprint_line(lang, &side.store, side.sprint.as_ref());
        let status = message(
            lang,
            match side.status {
                Status::Applied => Message::Applied,
                Status::Already => Message::Already,
                Status::Failed => Message::Failed,
            },
        );
        let mut line = format!("{sprint}  ·  {status}");
        if let Some(reason) = side.reason {
            line.push_str(&format!("  ·  {reason}"));
        }
        if let Some(count) = side.issue_count {
            let count = message(
                lang,
                if side.status == Status::Applied {
                    Message::DeletedCount(count)
                } else {
                    Message::DeleteCount(count)
                },
            );
            line.push_str(&format!("  ·  {count}"));
        }
        lines.push(line);
        if let Some(next) = side.next.as_ref() {
            lines.push(format!("  → {}", sprint_line(lang, &side.store, Some(next))));
        }
    }
    if let Some(reason) = report.reason {
        lines.push(format!("{}  ·  {reason}", message(lang, Message::Failed)));
    }
    lines.join("\n")
}

fn render_list(report: GroupsReport, lang: Lang) -> String {
    let mut lines = Vec::new();
    for group in report.groups {
        let mut heading = message(lang, Message::Group);
        if group.pending {
            heading.push_str(&format!("  ·  {}", message(lang, Message::CreationPending)));
        }
        if group.mismatch {
            heading.push_str(&format!("  ·  {}", message(lang, Message::Mismatch)));
        }
        lines.push(heading);
        for side in group.sides {
            let sprint = sprint_line(lang, &side.store, side.sprint.as_ref());
            lines.push(match side.reason {
                Some(reason) => format!("  {sprint}  ·  {reason}"),
                None => format!("  {sprint}"),
            });
        }
    }
    for candidate in report.candidates {
        lines.push(message(lang, Message::Candidate));
        for side in candidate {
            lines.push(format!("  {}", sprint_line(lang, &side.store, side.sprint.as_ref())));
        }
    }
    if lines.is_empty() {
        lines.push(message(lang, Message::NoGroups));
    }
    lines.join("\n")
}
