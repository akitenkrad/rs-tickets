//! Application command dispatch.

mod ledgers;
mod points;
mod settings;
mod sprint_groups;

pub use ledgers::{all_stores, store_default, store_list, store_remove, store_which, take_ledger_names, wants_all_stores};
pub use points::suggest_points;
pub use settings::config;
pub use sprint_groups::{execute_group, wants_sprint_group};

use std::io::{self, Read as _};
use std::path::Path;

use crate::cli::{
    Command, ImportCommand, LinkArgs, PriorityCommand, ProjectCommand, ProjectTypeCommand, RecurCommand, RenderCommand, SprintCommand, StatusCommand,
    ViewCommand, WorkflowCommand,
};
use crate::doctor;
use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang};
use crate::model::LinkType;
use crate::obsidian;
use crate::output;
use crate::store::Store;
use crate::store::issues::{CreateIssueInput, DuplicateIssueInput, EditIssueInput};
use crate::store::recur::{AddRecurInput, EditRecurInput};
use crate::store::sprints::CreateSprintInput;
use crate::store::views::{ViewDeleteOutput, ViewList, ViewListItem, ViewOutput};
use crate::views::{ViewDefinition, ViewSort, view_jql};

pub fn execute(store: &mut Store, command: Command, actor: &str, json: bool, lang: Lang) -> AppResult<String> {
    let linked =
        sprint_groups::local_mutation_id(&command).is_some_and(|id| crate::store::sprint_groups::has_group(store, id, lang).unwrap_or(false));
    let mut result = dispatch(store, command, actor, json, lang);
    if linked && result.is_ok() {
        output::human_stderr(&i18n::sprint_group_message(lang, i18n::SprintGroupMessage::OtherSidesUnchanged));
    }
    let notices = store.take_point_notices();
    if !json && !notices.is_empty() {
        let text = match &mut result {
            Ok(text) | Err(AppError::HumanReport { human: text, .. }) => Some(text),
            _ => None,
        };
        if let Some(text) = text {
            for notice in &notices {
                text.push('\n');
                text.push_str(&i18n::point_notice(lang, notice));
            }
        }
    }
    result
}

fn dispatch(store: &mut Store, command: Command, actor: &str, json: bool, lang: Lang) -> AppResult<String> {
    match command {
        Command::Points(arguments) => points::execute(store, arguments.command, actor, json, lang),
        Command::Doctor => {
            let report = doctor::inspect(store)?;
            if json {
                output::json_line(&report)
            } else {
                Ok(doctor::format_text(&report, lang))
            }
        }
        Command::Project(arguments) => match arguments.command {
            ProjectCommand::Create { key, name } => {
                let project = store.create_project(&key, &name, actor)?;
                if json {
                    output::json_line(&project)
                } else {
                    Ok(i18n::project_created(lang, &project.key, &project.name))
                }
            }
            ProjectCommand::Show { key } => {
                let key = store.resolve_project_key(&key)?;
                let project = store.project(&key)?;
                if json {
                    output::json_line(&project)
                } else {
                    Ok(output::project(&project, lang))
                }
            }
            ProjectCommand::List => {
                let projects = store.projects()?;
                if json {
                    output::json_line(&projects)
                } else {
                    Ok(output::projects(&projects, lang))
                }
            }
            ProjectCommand::Rename { old, new, name, yes } => {
                let old = store.resolve_project_key(&old)?;
                if !yes {
                    let preview = store.project_rename_counts(&old)?;
                    return Err(AppError::Invalid(i18n::project_rename_confirmation(
                        lang,
                        &old,
                        &new,
                        preview.issues,
                        preview.sprints,
                        preview.comments,
                        preview.labels,
                        preview.links,
                        preview.events,
                    )));
                }
                let renamed = store.rename_project(&old, &new, name.as_deref(), actor)?;
                if json {
                    output::json_line(&renamed)
                } else {
                    Ok(i18n::project_renamed(lang, &renamed.old, &renamed.new))
                }
            }
            ProjectCommand::Type(arguments) => match arguments.command {
                ProjectTypeCommand::Add {
                    project,
                    name,
                    hierarchy,
                    position,
                } => {
                    let project = store.resolve_project_key(&project)?;
                    let view = store.add_issue_type(&project, &name, hierarchy, position, actor)?;
                    if json {
                        output::json_line(&view)
                    } else {
                        Ok(i18n::issue_type_added(lang, &project, &name, hierarchy))
                    }
                }
                ProjectTypeCommand::Rename { project, old, new } => {
                    let project = store.resolve_project_key(&project)?;
                    let view = store.rename_issue_type(&project, &old, &new, actor)?;
                    if json {
                        output::json_line(&view)
                    } else {
                        Ok(i18n::issue_type_renamed(lang, &project, &old, &new))
                    }
                }
            },
            ProjectCommand::Require(arguments) => {
                let key = store.resolve_project_key(&arguments.key)?;
                let project = store.set_required_fields(&key, &arguments.issue_type, &arguments.field, true, actor)?;
                if json {
                    output::json_line(&project)
                } else {
                    Ok(i18n::required_fields_changed(lang, &key, &arguments.issue_type, &arguments.field, true))
                }
            }
            ProjectCommand::Unrequire(arguments) => {
                let key = store.resolve_project_key(&arguments.key)?;
                let project = store.set_required_fields(&key, &arguments.issue_type, &arguments.field, false, actor)?;
                if json {
                    output::json_line(&project)
                } else {
                    Ok(i18n::required_fields_changed(lang, &key, &arguments.issue_type, &arguments.field, false))
                }
            }
        },
        Command::Create(arguments) => {
            let description = text_argument(arguments.description, arguments.description_file.as_deref())?.unwrap_or_default();
            let project = store.resolve_project_key(&arguments.project)?;
            let parent = arguments.parent.as_deref().map(|key| store.resolve_issue_key(key)).transpose()?;
            let issue = store.create_issue(
                CreateIssueInput {
                    project,
                    issue_type: arguments.issue_type,
                    summary: arguments.summary,
                    parent,
                    priority: arguments.priority,
                    start: arguments.start,
                    due: arguments.due,
                    points: arguments.points,
                    labels: arguments.label,
                    description,
                },
                actor,
            )?;
            if json {
                output::json_line(&issue)
            } else {
                Ok(i18n::issue_created(lang, &issue.key, &issue.summary))
            }
        }
        Command::Duplicate(arguments) => {
            let parent = if arguments.no_parent { Some(None) } else { arguments.parent.map(Some) };
            let (source, issue) = store.duplicate_issue(
                &arguments.key,
                DuplicateIssueInput {
                    summary: arguments.summary,
                    parent,
                    start: arguments.start,
                    due: arguments.due,
                    link: arguments.link,
                    ..DuplicateIssueInput::default()
                },
                actor,
            )?;
            if json {
                output::json_line(&issue)
            } else {
                Ok(i18n::issue_duplicated(lang, &source, &issue.key, &issue.summary))
            }
        }
        Command::Show { key, comments, history } => {
            let key = store.resolve_issue_key(&key)?;
            let issue = store.issue(&key, comments, history)?;
            if json { output::json_line(&issue) } else { output::issue(&issue, lang) }
        }
        Command::Edit(arguments) => {
            let key = store.resolve_issue_key(&arguments.key)?;
            let before = (!json).then(|| store.issue(&key, false, false)).transpose()?;
            let description = text_argument(arguments.description, arguments.description_file.as_deref())?;
            let parent = if arguments.no_parent {
                Some(None)
            } else {
                arguments
                    .parent
                    .as_deref()
                    .map(|parent| store.resolve_issue_key(parent).map(Some))
                    .transpose()?
            };
            let priority = if arguments.clear_priority {
                Some(None)
            } else {
                arguments.priority.map(Some)
            };
            let start = if arguments.clear_start { Some(None) } else { arguments.start.map(Some) };
            let due = if arguments.clear_due { Some(None) } else { arguments.due.map(Some) };
            let points = if arguments.clear_points {
                Some(None)
            } else {
                arguments.points.map(Some)
            };
            let issue = store.edit_issue(
                &key,
                EditIssueInput {
                    summary: arguments.summary,
                    issue_type: arguments.issue_type,
                    parent,
                    priority,
                    start,
                    due,
                    points,
                    add_labels: arguments.add_label,
                    remove_labels: arguments.remove_label,
                    description,
                    if_version: arguments.if_version,
                },
                actor,
            )?;
            if json {
                output::json_line(&issue)
            } else if before.is_some_and(|before| before.version == issue.version) {
                Ok(i18n::no_changes(lang).to_owned())
            } else {
                Ok(i18n::issue_updated(lang, &issue.key, &issue.summary))
            }
        }
        Command::Transitions { key } => {
            let key = store.resolve_issue_key(&key)?;
            let transitions = store.transitions(&key)?;
            if json {
                output::json_line(&transitions)
            } else {
                Ok(output::transitions(&transitions, lang))
            }
        }
        Command::Transition { key, status, if_version } => {
            let key = store.resolve_issue_key(&key)?;
            let before = store.issue(&key, false, false)?;
            let (issue, completed_descendants) = store.transition_issue_with_descendants(&key, &status, if_version, actor)?;
            if !completed_descendants.is_empty() {
                output::human_stderr(&i18n::completed_descendants_info(lang, &issue.key, &completed_descendants));
            }
            if let Some(warning) = i18n::start_dates_skipped_warning(lang, &store.take_skipped_start_dates()) {
                output::human_stderr(&warning);
            }
            if json {
                output::json_line(&issue)
            } else {
                if before.version == issue.version {
                    Ok(i18n::no_changes(lang).to_owned())
                } else {
                    Ok(i18n::issue_transitioned(&issue.key, &before.status, &issue.status))
                }
            }
        }
        Command::Comment(arguments) => {
            let key = store.resolve_issue_key(&arguments.key)?;
            let body = text_argument(arguments.body, arguments.body_file.as_deref())?
                .ok_or_else(|| AppError::Invalid("comment body is required".to_owned()))?;
            let issue = store.add_comment(&key, &body, actor)?;
            if json {
                output::json_line(&issue)
            } else {
                Ok(i18n::issue_commented(lang, &issue.key))
            }
        }
        Command::Link(arguments) => change_link(store, arguments, true, actor, json, lang),
        Command::Unlink(arguments) => change_link(store, arguments, false, actor, json, lang),
        Command::Log(arguments) => {
            let operations = store.operations(arguments.limit, arguments.include_genesis)?;
            if json {
                output::json_line(&operations)
            } else {
                Ok(format_operations(&operations.operations, lang))
            }
        }
        Command::Status(arguments) => match arguments.command {
            StatusCommand::Add {
                key,
                name,
                category,
                pinned,
                position,
            } => {
                let key = store.resolve_project_key(&key)?;
                let project = store.add_status(&key, &name, &category, pinned, position, actor)?;
                if json {
                    output::json_line(&project)
                } else {
                    Ok(i18n::status_added(lang, &key, &name))
                }
            }
            StatusCommand::Pin { key, name } => {
                let key = store.resolve_project_key(&key)?;
                let project = store.pin_status(&key, &name, true, actor)?;
                if json {
                    output::json_line(&project)
                } else {
                    Ok(i18n::status_pinned(lang, &key, &name, true))
                }
            }
            StatusCommand::Unpin { key, name } => {
                let key = store.resolve_project_key(&key)?;
                let project = store.pin_status(&key, &name, false, actor)?;
                if json {
                    output::json_line(&project)
                } else {
                    Ok(i18n::status_pinned(lang, &key, &name, false))
                }
            }
            StatusCommand::Remove { key, name } => {
                let key = store.resolve_project_key(&key)?;
                let project = store.remove_status(&key, &name, actor)?;
                if json {
                    output::json_line(&project)
                } else {
                    Ok(i18n::status_removed(lang, &key, &name))
                }
            }
        },
        Command::Priority(arguments) => match arguments.command {
            PriorityCommand::List { key } => {
                let priorities = store.priority_list(&key)?;
                if json {
                    output::json_line(&priorities)
                } else {
                    let mut rows = vec![vec!["Name".to_owned(), "Position".to_owned()]];
                    rows.extend(
                        priorities
                            .priorities
                            .iter()
                            .map(|priority| vec![priority.name.clone(), priority.position.to_string()]),
                    );
                    Ok(crate::text::format_table(&rows).join("\n"))
                }
            }
            PriorityCommand::Add { key, name, position } => {
                let project = store.add_priority(&key, &name, position, actor)?;
                if json {
                    output::json_line(&project)
                } else {
                    Ok(match lang {
                        Lang::En => format!("Added priority {name} to {}", project.key),
                        Lang::Ja => format!("{} に優先度を追加しました：{name}", project.key),
                    })
                }
            }
            PriorityCommand::Move { key, name, position } => {
                let project = store.move_priority(&key, &name, position, actor)?;
                if json {
                    output::json_line(&project)
                } else {
                    Ok(match lang {
                        Lang::En => format!("Moved priority {name} in {}", project.key),
                        Lang::Ja => format!("{} の優先度を移動しました：{name}", project.key),
                    })
                }
            }
            PriorityCommand::Remove { key, name, clear, yes } => {
                if clear && !yes {
                    let (issues, templates) = store.priority_usage_counts(&key, &name)?;
                    return Err(AppError::Invalid(match lang {
                        Lang::En => format!(
                            "Would clear priority {name} from {issues} issue(s) and {templates} recurring template(s) in {key}, then remove it. Re-run with --yes."
                        ),
                        Lang::Ja => format!(
                            "{key} の課題 {issues} 件と定期課題テンプレート {templates} 件から優先度 {name} を消し，優先度を削除します．実行するには --yes を付けてください．"
                        ),
                    }));
                }
                let project = store.remove_priority(&key, &name, clear, actor)?;
                if json {
                    output::json_line(&project)
                } else {
                    Ok(match lang {
                        Lang::En => format!("Removed priority {name} from {}", project.key),
                        Lang::Ja => format!("{} から優先度を削除しました：{name}", project.key),
                    })
                }
            }
        },
        Command::Workflow(arguments) => match arguments.command {
            WorkflowCommand::Allow { key, to, from, name } => {
                let key = store.resolve_project_key(&key)?;
                let project = store.allow_transition(&key, from.as_deref(), &to, name.as_deref(), actor)?;
                if json {
                    output::json_line(&project)
                } else {
                    Ok(i18n::workflow_allowed(lang, &key, from.as_deref(), &to))
                }
            }
            WorkflowCommand::Clear { key } => {
                let key = store.resolve_project_key(&key)?;
                let project = store.clear_workflow(&key, actor)?;
                if json {
                    output::json_line(&project)
                } else {
                    Ok(i18n::workflow_cleared(lang, &key))
                }
            }
        },
        Command::List(arguments) => {
            let jql = if let Some(name) = arguments.view.as_deref() {
                let view = match arguments.project.as_deref() {
                    Some(project) => store.view(project, name)?,
                    None => store.view_by_unique_name(name)?,
                };
                let resolved = view_jql(store, &view.project, &view.definition, Some(&arguments.jql), crate::clock::today()?)?;
                print_view_warnings(&resolved.warnings, lang);
                resolved.jql
            } else {
                arguments.jql.clone()
            };
            if arguments.tree {
                let tree = store.issue_tree(&jql, arguments.limit, arguments.include_archived)?;
                if json { output::json_line(&tree) } else { Ok(output::tree(&tree, lang)) }
            } else {
                let list = store.list_issues(&jql, arguments.limit, arguments.include_archived)?;
                if json { output::json_line(&list) } else { Ok(output::list(&list, lang)) }
            }
        }
        Command::View(arguments) => match arguments.command {
            ViewCommand::List { project } => {
                let views = store.views(&project)?;
                let list = ViewList {
                    schema: "rs-tickets.views/v1",
                    views: views.iter().map(ViewListItem::from).collect(),
                };
                if json { output::json_line(&list) } else { Ok(format_views(&list, lang)) }
            }
            ViewCommand::Show { project, name } => {
                let view = store.view(&project, &name)?;
                let output = view_output(store, view)?;
                print_view_warnings(&output.warnings, lang);
                if json {
                    output::json_line(&output)
                } else {
                    Ok(format_view(&output, lang))
                }
            }
            ViewCommand::Save {
                project,
                name,
                jql,
                sort,
                show_done,
                backlog,
                yes,
            } => {
                let sort = sort.as_deref().map(ViewSort::parse).transpose()?;
                let definition = ViewDefinition::cli(jql, sort, show_done, backlog);
                let view = store.save_view(&project, &name, &definition, yes, actor)?;
                let output = view_output(store, view)?;
                print_view_warnings(&output.warnings, lang);
                if json {
                    output::json_line(&output)
                } else {
                    Ok(format_view(&output, lang))
                }
            }
            ViewCommand::Rename { project, old, new } => {
                let view = store.rename_view(&project, &old, &new, actor)?;
                let output = view_output(store, view)?;
                if json {
                    output::json_line(&output)
                } else {
                    Ok(format_view(&output, lang))
                }
            }
            ViewCommand::Delete { project, name, yes } => {
                if !yes {
                    let view = store.view(&project, &name)?;
                    let definition = serde_json::to_string(&view.definition)?;
                    return Err(AppError::Invalid(match lang {
                        Lang::En => format!("add --yes to delete view {} / {}: {definition}", view.project, view.name),
                        Lang::Ja => format!(
                            "ビュー {} / {} を削除するには --yes を付けてください：{definition}",
                            view.project, view.name
                        ),
                    }));
                }
                let view = store.delete_view(&project, &name, actor)?;
                let output = ViewDeleteOutput {
                    schema: "rs-tickets.view-deleted/v1",
                    project: view.project,
                    name: view.name,
                    definition: view.definition,
                    deleted: true,
                };
                if json {
                    output::json_line(&output)
                } else {
                    Ok(match lang {
                        Lang::En => format!("Deleted view {}", output.name),
                        Lang::Ja => format!("ビュー {} を削除しました", output.name),
                    })
                }
            }
        },
        Command::Stats(arguments) => {
            let stats = store.issue_stats(&arguments.jql)?;
            if json {
                output::json_line(&stats)
            } else {
                Ok(output::stats(&stats, lang))
            }
        }
        Command::Pick(arguments) => {
            let pick = store.pick_issues(&arguments.text, arguments.limit)?;
            if json { output::json_line(&pick) } else { Ok(output::pick(&pick, lang)) }
        }
        Command::Export(arguments) => {
            let report = crate::archive::export(store, &arguments.out)?;
            if json {
                output::json_line(&report)
            } else {
                Ok(i18n::exported(lang, &arguments.out.display().to_string()))
            }
        }
        Command::Restore { directory } => {
            reject_in_ledger(store, "restore")?;
            let report = crate::archive::restore(store, &directory)?;
            if json {
                output::json_line(&report)
            } else {
                Ok(i18n::restored(lang, &directory.display().to_string()))
            }
        }
        Command::Backup(arguments) => {
            let report = crate::backup::run(store, arguments.dir.as_deref())?;
            if !json {
                for mirror in &report.skipped_mirrors {
                    output::human_stderr(&i18n::skipped_mirror(lang, mirror));
                }
            }
            if json {
                output::json_line(&report)
            } else {
                Ok(i18n::backup_written(lang, &report.directory))
            }
        }
        Command::Import(arguments) => match arguments.command {
            ImportCommand::Formats { .. } => Err(AppError::Internal("import formats must be run by the terminal entry point".to_owned())),
            ImportCommand::File(arguments) => {
                let format = crate::import::select_format(&arguments.path, arguments.format.as_deref())?;
                let parsed = crate::import::read(&arguments.path, format)?;
                let defaults = crate::import::CommandDefaults {
                    project: arguments.project,
                    parent: arguments.parent,
                    issue_type: arguments.default_type,
                    due: arguments.default_due,
                    start: arguments.default_start,
                    priority: arguments.default_priority,
                    points: arguments.default_points,
                    description: arguments.default_description,
                    labels: (!arguments.default_labels.is_empty()).then_some(arguments.default_labels),
                };
                let source = arguments.path.display().to_string();
                let report = store.import_file(&parsed, &defaults, source, format.name(), arguments.dry_run, actor)?;
                if json {
                    output::json_line(&report)
                } else {
                    Ok(i18n::import_file_completed(lang, &report.created, report.dry_run))
                }
            }
            ImportCommand::Inbox(arguments) => {
                let defaults = crate::import::CommandDefaults {
                    project: arguments.project,
                    parent: arguments.parent,
                    issue_type: arguments.default_type,
                    due: arguments.default_due,
                    start: arguments.default_start,
                    priority: arguments.default_priority,
                    points: arguments.default_points,
                    description: arguments.default_description,
                    labels: (!arguments.default_labels.is_empty()).then_some(arguments.default_labels),
                };
                let report = store.import_inbox(&defaults, arguments.dry_run, actor)?;
                let human = i18n::import_inbox_completed(lang, &report);
                if report.failed() {
                    return Err(AppError::HumanReport {
                        report: serde_json::to_value(report)?,
                        human,
                    });
                }
                if json { output::json_line(&report) } else { Ok(human) }
            }
            ImportCommand::Jira(arguments) => {
                if arguments.phase != "convert" || !arguments.dry_run {
                    reject_in_ledger(store, "import jira")?;
                }
                if let Some(current) = store.project_alias_target(&arguments.project)? {
                    return Err(AppError::Invalid(i18n::renamed_project_import(lang, &arguments.project, &current)));
                }
                let overrides = crate::jira::FieldOverrides {
                    start: arguments.start_field,
                    sprint: arguments.sprint_field,
                    points: arguments.points_field,
                };
                let selected = if matches!(arguments.phase.as_str(), "fetch" | "all") {
                    #[cfg(feature = "jira-import")]
                    {
                        let credentials = crate::jira::JiraCredentials::load()?;
                        let client = crate::jira::HttpJiraClient::new(&arguments.site, credentials)?;
                        Some(crate::jira::fetch(
                            store,
                            &client,
                            &crate::jira::FetchOptions {
                                project: arguments.project.clone(),
                                since: arguments.since,
                                overrides: overrides.clone(),
                            },
                        )?)
                    }
                    #[cfg(not(feature = "jira-import"))]
                    return Err(AppError::Invalid(
                        "Jira fetching is disabled; install with `cargo install rs-tickets --features jira-import`".to_owned(),
                    ));
                } else {
                    None
                };
                if arguments.phase == "fetch" {
                    return if json {
                        output::json_line(&serde_json::json!({"schema":"rs-tickets.import-report/v1","phase":"fetch","project":arguments.project}))
                    } else {
                        Ok(i18n::jira_fetched(lang, &arguments.project))
                    };
                }
                let fields = match selected {
                    Some(fields) => fields,
                    None => crate::jira::selected_fields_from_raw(store, &overrides)?,
                };
                let options = crate::jira::ConvertOptions {
                    project: arguments.project,
                    fields,
                };
                let report = if arguments.dry_run {
                    crate::jira::convert_dry_run(store, &options)?
                } else {
                    crate::jira::convert(store, &options)?
                };
                if !report.local_conflicts.is_empty() {
                    return Err(AppError::Report(serde_json::to_value(report)?));
                }
                if json {
                    output::json_line(&report)
                } else {
                    Ok(i18n::jira_imported(lang, report.issue_types.values().sum::<u64>()))
                }
            }
            ImportCommand::Verify(arguments) => {
                #[cfg(feature = "jira-import")]
                {
                    let credentials = crate::jira::JiraCredentials::load()?;
                    let client = crate::jira::HttpJiraClient::new(&arguments.site, credentials)?;
                    let report = crate::jira::verify(store, &client, &arguments.project)?;
                    if !report.matches {
                        return Err(AppError::Report(serde_json::to_value(report)?));
                    }
                    if json {
                        output::json_line(&report)
                    } else {
                        Ok(i18n::jira_verified(lang, &arguments.project))
                    }
                }
                #[cfg(not(feature = "jira-import"))]
                let _ = arguments;
                #[cfg(not(feature = "jira-import"))]
                return Err(AppError::Invalid(
                    "Jira verification is disabled; install with `cargo install rs-tickets --features jira-import`".to_owned(),
                ));
            }
        },
        Command::Sprint(arguments) => match arguments.command {
            SprintCommand::List { project, state } => {
                let project = store.resolve_project_key(&project)?;
                let sprints = store.sprints(&project, &state)?;
                if json {
                    output::json_line(&sprints)
                } else {
                    Ok(output::sprints(&sprints, lang))
                }
            }
            SprintCommand::Show { id, issues } => {
                let sprint = store.sprint(id, issues)?;
                if json {
                    output::json_line(&sprint)
                } else {
                    Ok(output::sprint(&sprint, lang))
                }
            }
            SprintCommand::Create {
                project,
                name,
                start,
                end,
                goal,
                ..
            } => {
                let project = store.resolve_project_key(&project.expect("single-ledger create requires --project"))?;
                let sprint = store.create_sprint(
                    CreateSprintInput {
                        project,
                        name,
                        start,
                        end,
                        goal,
                    },
                    actor,
                )?;
                if json {
                    output::json_line(&sprint)
                } else {
                    Ok(i18n::sprint_created(lang, sprint.sprint.id, &sprint.sprint.name))
                }
            }
            SprintCommand::Edit(arguments) => {
                let id = sprint_groups::single_number(&arguments.id, lang)?;
                let sprint = store.edit_sprint(id, sprint_groups::edit_input(arguments), actor)?;
                if json {
                    output::json_line(&sprint)
                } else {
                    Ok(i18n::sprint_updated(lang, sprint.sprint.id, &sprint.sprint.name))
                }
            }
            SprintCommand::Start { id, .. } => {
                let id = sprint_groups::single_number(&id, lang)?;
                let sprint = store.start_sprint(id, actor)?;
                if json {
                    output::json_line(&sprint)
                } else {
                    Ok(i18n::sprint_started(lang, sprint.sprint.id, &sprint.sprint.name))
                }
            }
            SprintCommand::Complete { id, carry_over, .. } => {
                let id = sprint_groups::single_number(&id, lang)?;
                let sprint = store.complete_sprint(id, &carry_over, actor)?;
                if json {
                    output::json_line(&sprint)
                } else {
                    Ok(i18n::sprint_completed(lang, sprint.sprint.id, &sprint.sprint.name))
                }
            }
            SprintCommand::Delete { id, yes, .. } => {
                let id = sprint_groups::single_number(&id, lang)?;
                // Refuse a closed sprint before previewing, so the preview never suggests that `--yes` would work.
                if store.sprint(id, false)?.sprint.state == "closed" {
                    return Err(AppError::Workflow("closed sprints cannot be deleted".to_owned()));
                }
                if !yes {
                    let count = store.sprint_issue_count(id)?;
                    return Err(AppError::Invalid(i18n::sprint_delete_confirmation(lang, count)));
                }
                let deleted = store.delete_sprint(id, actor)?;
                if json {
                    output::json_line(&deleted)
                } else {
                    Ok(i18n::sprint_deleted(lang, deleted.id, &deleted.name, deleted.returned_to_backlog.len()))
                }
            }
            SprintCommand::Link { .. } | SprintCommand::Unlink { .. } | SprintCommand::Groups { .. } => {
                Err(AppError::Internal("sprint group command needs a ledger registry".to_owned()))
            }
            SprintCommand::Add { id, keys } => {
                let keys = keys.iter().map(|key| store.resolve_issue_key(key)).collect::<AppResult<Vec<_>>>()?;
                let sprint = store.add_to_sprint(id, &keys, actor)?;
                if json {
                    output::json_line(&sprint)
                } else {
                    Ok(i18n::sprint_added(lang, keys.len(), sprint.sprint.id, &sprint.sprint.name))
                }
            }
            SprintCommand::Remove { keys } => {
                let keys = keys.iter().map(|key| store.resolve_issue_key(key)).collect::<AppResult<Vec<_>>>()?;
                let removed = store.remove_from_sprints(&keys, actor)?;
                if json {
                    output::json_line(&serde_json::json!({
                        "schema": "rs-tickets.sprint-membership/v1",
                        "removed": removed,
                    }))
                } else {
                    Ok(i18n::sprint_removed(lang, removed.len()))
                }
            }
            SprintCommand::Burndown { id } => {
                let burndown = store.burndown(id)?;
                if json {
                    output::json_line(&burndown)
                } else {
                    Ok(output::burndown(&burndown, lang))
                }
            }
            SprintCommand::Velocity { project, last } => {
                let velocity = store.velocity(&project, last)?;
                if json {
                    output::json_line(&velocity)
                } else {
                    Ok(output::velocity(&velocity, lang))
                }
            }
        },
        Command::Notes { key } => {
            let configured = crate::config::load(store.path())?;
            let notes = obsidian::issue_notes(store, &configured.obsidian, &key)?;
            if json {
                output::json_line(&notes)
            } else {
                Ok(output::notes(&notes, lang))
            }
        }
        Command::Open { key, number, print } => {
            let configured = crate::config::load(store.path())?;
            let notes = obsidian::issue_notes(store, &configured.obsidian, &key)?;
            let note = number
                .checked_sub(1)
                .and_then(|index| notes.notes.get(index))
                .ok_or_else(|| AppError::NotFound(format!("no notes for {}", notes.key)))?;
            let uri = note
                .uri
                .as_deref()
                .ok_or_else(|| AppError::Invalid(format!("note {} cannot be opened without an Obsidian vault name", note.path)))?;
            if !print {
                obsidian::open_uri(uri, configured.obsidian.opener.as_deref())?;
            }
            Ok(uri.to_owned())
        }
        Command::Recur(arguments) => match arguments.command {
            RecurCommand::Add(arguments) => {
                let description = text_argument(arguments.description, arguments.description_file.as_deref())?.unwrap_or_default();
                let view = store.add_recur_rule(
                    AddRecurInput {
                        project: arguments.project,
                        name: arguments.name,
                        summary_template: arguments.summary,
                        issue_type: arguments.issue_type,
                        parent: arguments.parent,
                        priority: arguments.priority,
                        labels: arguments.label,
                        description_template: description,
                        story_points: arguments.points,
                        frequency: arguments.frequency,
                        interval: arguments.interval,
                        weekday: arguments.weekday,
                        month_day: arguments.month_day,
                        duration_days: arguments.duration,
                        first_date: arguments.first_date,
                        until_date: arguments.until,
                        horizon_days: arguments.horizon,
                    },
                    actor,
                )?;
                if json {
                    output::json_line(&view)
                } else {
                    Ok(format!("Added recurring rule {}/{}", view.rule.project, view.rule.name))
                }
            }
            RecurCommand::List { project } => {
                let view = store.recur_rules(project.as_deref())?;
                if json {
                    output::json_line(&view)
                } else if view.rules.is_empty() {
                    Ok("No recurring rules.".to_owned())
                } else {
                    Ok(view
                        .rules
                        .iter()
                        .map(|rule| {
                            format!(
                                "{}/{}  {}  next={}  {}",
                                rule.project,
                                rule.name,
                                rule.schedule,
                                rule.next.as_deref().unwrap_or("-"),
                                if rule.paused { "paused" } else { "active" }
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n"))
                }
            }
            RecurCommand::Show { project, name } => {
                let view = store.show_recur_rule(&project, &name)?;
                if json {
                    output::json_line(&view)
                } else {
                    Ok(format!(
                        "{}/{}\n{}",
                        view.rule.project,
                        view.rule.name,
                        view.next
                            .iter()
                            .map(|item| format!("{}  {}", item.date, item.summary))
                            .collect::<Vec<_>>()
                            .join("\n")
                    ))
                }
            }
            RecurCommand::Edit(arguments) => {
                let description = text_argument(arguments.description, arguments.description_file.as_deref())?;
                let labels = (!arguments.label.is_empty()).then_some(arguments.label);
                let view = store.edit_recur_rule(
                    &arguments.project,
                    &arguments.name,
                    EditRecurInput {
                        summary_template: arguments.summary,
                        issue_type: arguments.issue_type,
                        parent: arguments.parent,
                        priority: arguments.priority,
                        labels,
                        description_template: description,
                        story_points: arguments.points,
                        frequency: arguments.frequency,
                        interval: arguments.interval,
                        weekday: arguments.weekday,
                        month_day: arguments.month_day,
                        duration_days: arguments.duration,
                        first_date: arguments.first_date,
                        until_date: arguments.until,
                        horizon_days: arguments.horizon,
                    },
                    actor,
                )?;
                if json {
                    output::json_line(&view)
                } else {
                    Ok(format!("Updated recurring rule {}/{}", view.rule.project, view.rule.name))
                }
            }
            RecurCommand::Pause { project, name } => {
                let view = store.set_recur_paused(&project, &name, true, actor)?;
                if json {
                    output::json_line(&view)
                } else {
                    Ok(format!("Paused recurring rule {}/{}", view.rule.project, view.rule.name))
                }
            }
            RecurCommand::Resume { project, name } => {
                let view = store.set_recur_paused(&project, &name, false, actor)?;
                if json {
                    output::json_line(&view)
                } else {
                    Ok(format!("Resumed recurring rule {}/{}", view.rule.project, view.rule.name))
                }
            }
            RecurCommand::Remove { project, name, yes } => {
                let view = store.remove_recur_rule(&project, &name, yes, actor)?;
                if json {
                    output::json_line(&view)
                } else if view.removed {
                    Ok(format!("Removed recurring rule {}/{}", view.project, view.name))
                } else {
                    Ok(format!("Would remove recurring rule {}/{}. Re-run with --yes.", view.project, view.name))
                }
            }
            RecurCommand::Run {
                today,
                dry_run,
                project,
                rule,
            } => {
                let today = today
                    .as_deref()
                    .map(|value| {
                        crate::time::parse_date(value).ok_or_else(|| AppError::Invalid("today must be a date in YYYY-MM-DD format".to_owned()))
                    })
                    .transpose()?
                    .unwrap_or(crate::clock::today()?);
                let view = store.run_recur(today, dry_run, project.as_deref(), rule.as_deref(), actor)?;
                if json {
                    output::json_line(&view)
                } else if view.created.is_empty() {
                    Ok("No recurring issues due.".to_owned())
                } else {
                    Ok(view
                        .created
                        .iter()
                        .map(|item| {
                            let text = format!("{}  {}  {}–{}", item.key, item.summary, item.start, item.due);
                            if view.dry_run
                                && let Some(points) = item.rule_points
                            {
                                format!("{text}\n{}", i18n::point_rule_applied(lang, &item.key, points, true))
                            } else {
                                text
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n"))
                }
            }
        },
        Command::Snapshot(arguments) => {
            let (snapshot, path) = crate::snapshot::write_requested(store, arguments.out.as_deref())?;
            if json {
                output::json_line(&snapshot)
            } else {
                Ok(i18n::snapshot_written(lang, &path.display().to_string()))
            }
        }
        Command::Render(arguments) => {
            let outcome = match arguments.command {
                RenderCommand::Wbs {
                    out,
                    jql,
                    from,
                    to,
                    all,
                    width,
                } => crate::viz::png::render_wbs(
                    store,
                    crate::viz::png::WbsRenderOptions {
                        out: &out,
                        jql: &jql,
                        from: from.as_deref(),
                        to: to.as_deref(),
                        all,
                        width,
                    },
                    lang,
                )?,
                RenderCommand::Burndown { id, out, width } => crate::viz::png::render_sprint_burndown(store, id, &out, width, lang)?,
            };
            if let Some(warning) = outcome.warning {
                output::human_stderr(&warning);
            }
            Ok(outcome.message)
        }
        Command::Tui(_) => Err(AppError::Internal("the TUI must be run by the terminal entry point".to_owned())),
        Command::Store(_) | Command::Sync(_) | Command::Config(_) => {
            Err(AppError::Internal("ledger commands must be run by the terminal entry point".to_owned()))
        }
    }
}

/// Writes that bypass the operation log (they write rows directly, without field clocks) are
/// refused in a ledger (07 §6 L10): another machine would never see them.
fn reject_in_ledger(store: &Store, command: &str) -> AppResult<()> {
    match store.ledger_root() {
        Some(root) => Err(AppError::Invalid(format!(
            "{command} writes outside the operation log and cannot be used in the ledger at {}; use --db with a single file",
            root.display()
        ))),
        None => Ok(()),
    }
}

/// `store init`.
pub fn store_init(name: &str, from: Option<&Path>, remote: Option<&str>, actor: &str, json: bool, lang: Lang) -> AppResult<String> {
    let report = crate::store::ledger::init(name, from, remote, actor)?;
    if json {
        output::json_line(&report)
    } else {
        let mut lines = vec![i18n::store_initialized(
            lang,
            &report.name,
            &report.path,
            report.genesis.groups,
            report.genesis.operations,
        )];
        if !report.source_changes.same {
            lines.push(i18n::store_init_changes(lang));
            for column in &report.source_changes.differing_columns {
                lines.push(format!("  {}.{}: {}", column.table, column.column, column.rows));
            }
        }
        if let Some(remote) = &report.git.remote
            && report.git.pushed
        {
            lines.push(i18n::store_pushed(lang, remote));
        }
        if let Some(warning) = &report.git.warning {
            lines.push(i18n::warning_line(lang, warning));
        }
        Ok(lines.join("\n"))
    }
}

/// `store clone <name> <url>`.
pub fn store_clone(name: &str, url: &str, json: bool, lang: Lang) -> AppResult<String> {
    let report = crate::store::ledger::clone(name, url)?;
    if json {
        output::json_line(&report)
    } else {
        Ok(i18n::store_cloned(lang, &report.name, &report.path, report.groups))
    }
}

/// The output of `sync`.
pub fn sync_report(report: &crate::store::git_sync::SyncReport, json: bool, lang: Lang) -> AppResult<String> {
    if json {
        output::json_line(report)
    } else if report.status == "busy" {
        Ok(i18n::sync_busy(lang, &report.ledger))
    } else {
        Ok(i18n::sync_done(
            lang,
            &report.ledger,
            report.imported_groups,
            report.pushed_commits,
            report.remote,
        ))
    }
}

/// The output of `sync status`.
pub fn sync_status_report(report: &crate::store::git_sync::StatusReport, json: bool, lang: Lang) -> AppResult<String> {
    if json {
        return output::json_line(report);
    }
    let labels = i18n::sync_status_labels(lang);
    let none = labels.none;
    let mut lines = vec![format!("{}: {}", labels.ledger, report.ledger)];
    lines.push(format!(
        "{}: {}",
        labels.remote,
        if !report.git {
            labels.no_git.to_owned()
        } else {
            report.remote.clone().unwrap_or_else(|| labels.no_remote.to_owned())
        }
    ));
    if let Some(unpushed) = report.unpushed {
        lines.push(format!("{}: {unpushed}", labels.unpushed));
    }
    lines.push(format!(
        "{}: {}",
        labels.last_success,
        report.last_success.as_ref().map_or_else(|| none.to_owned(), |event| event.at.clone())
    ));
    lines.push(format!(
        "{}: {}",
        labels.last_failure,
        report
            .last_failure
            .as_ref()
            .map_or_else(|| none.to_owned(), |event| format!("{} {}", event.at, event.message))
    ));
    if !report.recent_rekeys.is_empty() {
        lines.push(format!("{}:", labels.rekeys));
        for rekey in &report.recent_rekeys {
            let rekeyed = crate::store::rekey::Rekeyed {
                kind: rekey.kind.clone(),
                old: rekey.old.clone(),
                new: rekey.new.clone(),
            };
            lines.push(format!("  {}  {}", rekey.at, rekeyed.line()));
        }
    }
    lines.push(format!("{}:", labels.replicas));
    for replica in &report.replicas {
        lines.push(format!(
            "  {}{}  {}  {}",
            replica.replica,
            if replica.own { labels.own } else { "" },
            replica.host.as_deref().unwrap_or(none),
            replica.last_hlc.as_deref().unwrap_or(none)
        ));
    }
    Ok(lines.join("\n"))
}

/// Checks the Git tree before `sync verify` opens the database under `local`.
pub fn warn_verified_head(database: &Path, lang: Lang) -> AppResult<()> {
    let root = crate::store::ledger::root_of_database(database).ok_or_else(|| not_a_ledger("sync verify"))?;
    let repo = crate::git::Repo::new(&root);
    if crate::git::available() && repo.is_repository() && repo.succeeds(&["rev-parse", "-q", "--verify", "HEAD"])? {
        let head = repo.commit_id("HEAD")?;
        match repo.check_ledger_tree(&head) {
            Err(AppError::TrackedLedgerLocal { entry }) => output::human_stderr(&i18n::sync_head_tracks_local(lang, &entry)),
            result => result?,
        }
    }
    Ok(())
}

/// `sync verify`. Returns the output and whether the databases agree.
pub fn sync_verify(store: &Store, json: bool, lang: Lang) -> AppResult<(String, bool)> {
    let root = ledger_root(store)?;
    let report = crate::store::ledger::verify(store, &root)?;
    let output = if json {
        output::json_line(&report)?
    } else if report.same {
        i18n::sync_verified(lang, &report.ledger, report.groups)
    } else {
        format!(
            "{}\n{}",
            i18n::sync_verify_failed(lang, &report.ledger),
            crate::store::ledger::describe_differences(&report.comparison)
        )
    };
    Ok((output, report.same))
}

/// `sync rebuild`.
pub fn sync_rebuild(database: &Path, json: bool, lang: Lang) -> AppResult<String> {
    let root = crate::store::ledger::root_of_database(database).ok_or_else(|| not_a_ledger("sync rebuild"))?;
    let report = crate::store::ledger::rebuild(&root)?;
    if json {
        output::json_line(&report)
    } else {
        Ok(i18n::sync_rebuilt(lang, &report.ledger, report.groups, report.backup.as_deref()))
    }
}

fn ledger_root(store: &Store) -> AppResult<std::path::PathBuf> {
    store.ledger_root().map(Path::to_owned).ok_or_else(|| not_a_ledger("sync verify"))
}

pub fn not_a_ledger(command: &str) -> AppError {
    AppError::Invalid(format!(
        "{command} needs a ledger: open one with --store <name> (--db and RS_TICKETS_DB name a single file that does not sync)"
    ))
}

pub fn import_formats(format: Option<&str>, json: bool, lang: Lang) -> AppResult<String> {
    crate::import::formats::render(format, json, lang)
}

/// Returns whether a successful command may have changed database state.
/// Whether the command creates an issue or a sprint: it then fetches first (05 §6.1).
pub fn creates_numbered_entity(command: &Command) -> bool {
    matches!(command, Command::Create(_) | Command::Duplicate(_))
        || matches!(command, Command::Import(arguments) if matches!(arguments.command, ImportCommand::File(_) | ImportCommand::Inbox(_)))
        || matches!(command, Command::Sprint(arguments) if matches!(&arguments.command, SprintCommand::Create { .. })
            || matches!(&arguments.command, SprintCommand::Complete { carry_over, .. } if carry_over == "new"))
}

pub fn writes_database(command: &Command) -> bool {
    match command {
        Command::Project(arguments) => !matches!(arguments.command, ProjectCommand::Show { .. } | ProjectCommand::List),
        Command::Create(_)
        | Command::Duplicate(_)
        | Command::Edit(_)
        | Command::Transition { .. }
        | Command::Comment(_)
        | Command::Link(_)
        | Command::Unlink(_)
        | Command::Status(_)
        | Command::Workflow(_)
        | Command::View(crate::cli::ViewArgs {
            command: ViewCommand::Save { .. } | ViewCommand::Rename { .. } | ViewCommand::Delete { yes: true, .. },
        })
        | Command::Restore { .. } => true,
        Command::Points(arguments) => matches!(arguments.command, crate::cli::PointsCommand::Recalc { apply: true, .. }),
        Command::Priority(arguments) => !matches!(arguments.command, PriorityCommand::List { .. }),
        Command::Recur(arguments) => !matches!(
            arguments.command,
            RecurCommand::List { .. } | RecurCommand::Show { .. } | RecurCommand::Remove { yes: false, .. } | RecurCommand::Run { dry_run: true, .. }
        ),
        Command::Import(arguments) => match &arguments.command {
            ImportCommand::Formats { .. } => false,
            ImportCommand::File(arguments) => !arguments.dry_run,
            ImportCommand::Inbox(arguments) => !arguments.dry_run,
            ImportCommand::Jira(arguments) => arguments.phase != "convert" || !arguments.dry_run,
            ImportCommand::Verify(_) => false,
        },
        Command::Sprint(arguments) => !matches!(
            arguments.command,
            SprintCommand::List { .. } | SprintCommand::Show { .. } | SprintCommand::Burndown { .. } | SprintCommand::Velocity { .. }
        ),
        Command::Doctor
        | Command::Show { .. }
        | Command::Transitions { .. }
        | Command::List(_)
        | Command::View(_)
        | Command::Stats(_)
        | Command::Pick(_)
        | Command::Export(_)
        | Command::Backup(_)
        | Command::Log(_)
        | Command::Snapshot(_)
        | Command::Notes { .. }
        | Command::Open { .. }
        | Command::Render(_)
        | Command::Tui(_)
        | Command::Store(_)
        | Command::Sync(_)
        | Command::Config(_) => false,
    }
}

/// Whether successful stdout is intended to be consumed verbatim instead of read by a person.
pub fn stdout_is_machine_readable(command: &Command) -> bool {
    matches!(command, Command::Open { print: true, .. })
}

fn view_output(store: &Store, view: crate::store::views::StoredView) -> AppResult<ViewOutput> {
    let resolved = view_jql(store, &view.project, &view.definition, None, crate::clock::today()?)?;
    Ok(ViewOutput {
        schema: "rs-tickets.view/v1",
        project: view.project,
        name: view.name,
        definition: view.definition,
        resulting_jql: resolved.jql,
        created: view.created,
        updated: view.updated,
        warnings: resolved.warnings,
    })
}

fn print_view_warnings(warnings: &[String], lang: Lang) {
    for warning in warnings {
        match lang {
            Lang::En => output::human_stderr(&format!("warning: {warning}")),
            Lang::Ja => output::human_stderr(&format!("警告：{warning}")),
        }
    }
}

fn format_views(list: &ViewList, lang: Lang) -> String {
    let mut rows = vec![match lang {
        Lang::En => vec!["Name".to_owned(), "Summary".to_owned(), "Updated".to_owned()],
        Lang::Ja => vec!["名前".to_owned(), "概要".to_owned(), "更新日時".to_owned()],
    }];
    rows.extend(
        list.views
            .iter()
            .map(|view| vec![view.name.clone(), view.summary.clone(), view.updated.clone()]),
    );
    crate::text::format_table(&rows).join("\n")
}

fn format_view(view: &ViewOutput, lang: Lang) -> String {
    match lang {
        Lang::En => format!(
            "{} / {}\nDefinition: {}\nJQL: {}",
            view.project,
            view.name,
            serde_json::to_string(&view.definition).unwrap_or_default(),
            view.resulting_jql
        ),
        Lang::Ja => format!(
            "{} / {}\n定義：{}\nJQL：{}",
            view.project,
            view.name,
            serde_json::to_string(&view.definition).unwrap_or_default(),
            view.resulting_jql
        ),
    }
}

fn format_operations(operations: &[crate::store::operations::OperationView], lang: Lang) -> String {
    let mut lines = vec![match lang {
        Lang::En => "ID  Time  Actor  Kind  Summary".to_owned(),
        Lang::Ja => "ID  時刻  実行者  種別  概要".to_owned(),
    }];
    for operation in operations {
        let at = crate::time::parse_timestamp(&operation.at)
            .map(crate::time::format_local_second)
            .unwrap_or_else(|_| operation.at.clone());
        lines.push(format!(
            "{}  {}  {}  {}  {}",
            operation.id,
            at,
            operation.actor,
            operation.kind,
            i18n::operation_summary(lang, &operation.summary),
        ));
    }
    lines.join("\n")
}

fn text_argument(value: Option<String>, file: Option<&Path>) -> AppResult<Option<String>> {
    match (value, file) {
        (Some(value), None) => Ok(Some(value)),
        (None, Some(path)) if path == Path::new("-") => {
            let mut value = String::new();
            io::stdin().read_to_string(&mut value)?;
            Ok(Some(value))
        }
        (None, Some(path)) => Ok(Some(std::fs::read_to_string(path)?)),
        (None, None) => Ok(None),
        (Some(_), Some(_)) => Err(AppError::Invalid("text and file options are mutually exclusive".to_owned())),
    }
}

fn change_link(store: &mut Store, arguments: LinkArgs, add: bool, actor: &str, json: bool, lang: Lang) -> AppResult<String> {
    let link_type = if arguments.relates {
        LinkType::Relates
    } else if arguments.blocks {
        LinkType::Blocks
    } else if arguments.duplicates {
        LinkType::Duplicate
    } else if arguments.clones {
        LinkType::Cloners
    } else {
        return Err(AppError::Invalid("link type is required".to_owned()));
    };
    let key = store.resolve_issue_key(&arguments.key)?;
    let other = store.resolve_issue_key(&arguments.other)?;
    let before = (!json).then(|| store.issue(&key, false, false)).transpose()?;
    let issue = store.change_link(&key, &other, link_type, add, actor)?;
    if json {
        output::json_line(&issue)
    } else if before.is_some_and(|before| before.links == issue.links) {
        Ok(i18n::no_changes(lang).to_owned())
    } else {
        Ok(i18n::issue_linked(
            lang,
            &key,
            &other,
            link_type.database_name(),
            link_type.outward_verb(),
            add,
        ))
    }
}
