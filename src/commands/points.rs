//! Terminal commands for local story point rules and parent totals.

use std::collections::BTreeSet;
use std::io::{self, IsTerminal as _, Write as _};
use std::path::Path;

use serde::Serialize;
use toml_edit::{ArrayOfTables, InlineTable, Item, Table};

use crate::cli::{PointRulesCommand, PointsCommand, SuggestPointsArgs};
use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang};
use crate::output;
use crate::store::points::suggest::{self, Cancellation, Plan, Report, Status};
use crate::store::points::{PointRule, RuleProblem, read_rules, rule_table_item};
use crate::store::{LedgerNames, Store};

#[derive(Serialize)]
struct RuleRow {
    number: usize,
    parent: Option<String>,
    #[serde(rename = "type")]
    issue_type: Option<String>,
    summary: Option<String>,
    points: Option<f64>,
    reason: Option<&'static str>,
}

#[derive(Serialize)]
struct RulesReport {
    schema: &'static str,
    rules: Vec<RuleRow>,
}

pub(super) fn execute(store: &mut Store, command: PointsCommand, actor: &str, json: bool, lang: Lang) -> AppResult<String> {
    match command {
        PointsCommand::Rules { command } => rules(store, command, json, lang),
        PointsCommand::Suggest(arguments) => {
            let review = review(store.path(), &arguments, json, lang)?;
            let (output, _, _) = finish_review(review, Some(store), actor, json, lang)?;
            Ok(output)
        }
        PointsCommand::Recalc { keys, project, apply } => {
            let report = store.recalc_points(&keys, project.as_deref(), apply, actor)?;
            if json {
                output::json_line(&report)
            } else if report.changes.is_empty() {
                Ok(i18n::points_recalc_empty(lang).to_owned())
            } else {
                Ok(report
                    .changes
                    .iter()
                    .map(|change| i18n::points_recalc_row(lang, change, apply))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
        }
    }
}

fn rules(store: &Store, command: Option<PointRulesCommand>, json: bool, lang: Lang) -> AppResult<String> {
    let path = crate::config::path(store.path());
    let mut document = super::settings::read(&path)?;
    let message = match command {
        None => None,
        Some(PointRulesCommand::Add {
            parent,
            issue_type,
            summary,
            points,
        }) => {
            if parent.is_none() && issue_type.is_none() && summary.is_none() {
                return Err(AppError::Invalid(i18n::point_rule_problem(lang, RuleProblem::NoConditions).to_owned()));
            }
            if !points.is_finite() || points < 0.0 {
                return Err(AppError::Invalid(i18n::point_rule_problem(lang, RuleProblem::InvalidPoints).to_owned()));
            }
            let rule = PointRule {
                parent,
                issue_type,
                summary,
                points: Some(points),
                problem: None,
            };
            if !store.validate_point_rule_targets(&rule)? {
                return Err(AppError::Invalid(i18n::point_rule_unknown_type(
                    lang,
                    rule.issue_type.as_deref().unwrap_or_default(),
                )));
            }
            let number = read_rules(&document).len() + 1;
            if !document.contains_key("points") {
                document.insert("points", Item::Table(Table::new()));
            }
            let table = document
                .get_mut("points")
                .and_then(Item::as_table_mut)
                .ok_or_else(|| AppError::Invalid(i18n::points_section_invalid(lang).to_owned()))?;
            if !table.contains_key("rules") {
                table.insert("rules", Item::ArrayOfTables(ArrayOfTables::new()));
            }
            let rules = table.get_mut("rules").expect("rules item");
            if let Some(rules) = rules.as_array_of_tables_mut() {
                let mut table = Table::new();
                for (field, value) in rule_table_item(&rule) {
                    table.insert(field, Item::Value(value));
                }
                rules.push(table);
            } else if let Some(rules) = rules.as_array_mut() {
                let mut table = InlineTable::new();
                for (field, value) in rule_table_item(&rule) {
                    table.insert(field, value);
                }
                rules.push(table);
            } else {
                return Err(AppError::Invalid(i18n::point_rule_problem(lang, RuleProblem::List).to_owned()));
            }
            Some(i18n::point_rule_changed(lang, number, true))
        }
        Some(PointRulesCommand::Remove { number }) => {
            if number == 0 || number > read_rules(&document).len() {
                return Err(AppError::Invalid(i18n::point_rule_unknown_number(lang, number)));
            }
            let table = document
                .get_mut("points")
                .and_then(Item::as_table_like_mut)
                .ok_or_else(|| AppError::Invalid(i18n::points_section_invalid(lang).to_owned()))?;
            let rules = table.get_mut("rules").expect("rules item");
            if let Some(rules) = rules.as_array_of_tables_mut() {
                rules.remove(number - 1);
                if rules.is_empty() {
                    table.remove("rules");
                }
            } else if let Some(rules) = rules.as_array_mut() {
                rules.remove(number - 1);
            } else {
                table.remove("rules");
            }
            Some(i18n::point_rule_changed(lang, number, false))
        }
    };
    if message.is_some() {
        std::fs::write(&path, document.to_string())?;
    }
    let rules = read_rules(&document)
        .into_iter()
        .enumerate()
        .map(|(index, rule)| RuleRow {
            number: index + 1,
            parent: rule.parent,
            issue_type: rule.issue_type,
            summary: rule.summary,
            points: rule.points.filter(|value| value.is_finite()),
            reason: rule
                .problem
                .map(|problem| i18n::point_rule_problem(if json { Lang::En } else { lang }, problem)),
        })
        .collect::<Vec<_>>();
    if json {
        output::json_line(&RulesReport {
            schema: "rs-tickets.points-rules/v1",
            rules,
        })
    } else if let Some(message) = message {
        Ok(message)
    } else if rules.is_empty() {
        Ok(i18n::point_rules_empty(lang).to_owned())
    } else {
        Ok(rules
            .into_iter()
            .map(|rule| {
                let conditions = [("parent", rule.parent), ("type", rule.issue_type), ("summary", rule.summary)]
                    .into_iter()
                    .filter_map(|(field, value)| value.map(|value| format!("{field}={value:?}")))
                    .collect::<Vec<_>>()
                    .join(", ");
                i18n::point_rule_row(lang, rule.number, &conditions, rule.points, rule.reason)
            })
            .collect::<Vec<_>>()
            .join("\n"))
    }
}

pub fn suggest_points(
    database: &Path,
    arguments: &SuggestPointsArgs,
    actor: &str,
    json: bool,
    lang: Lang,
    names: LedgerNames,
    after_write: impl FnOnce(&mut Store),
) -> AppResult<(String, bool)> {
    let review = review(database, arguments, json, lang)?;
    let mut store = (!review.selected.is_empty()).then(|| Store::open(database)).transpose()?;
    if let Some(store) = store.as_mut() {
        store.set_names(names);
    }
    let (output, failed, applied) = finish_review(review, store.as_mut(), actor, json, lang)?;
    if let Some(store) = store.as_mut()
        && applied > 0
    {
        after_write(store);
    }
    Ok((output, failed))
}

struct Review {
    report: Report,
    selected: Vec<usize>,
    interactive: bool,
}

fn review(database: &Path, arguments: &SuggestPointsArgs, json: bool, lang: Lang) -> AppResult<Review> {
    let plan = Plan::open(
        database,
        &arguments.keys,
        arguments.project.as_deref(),
        arguments.limit,
        !arguments.no_estimate,
        lang,
    )?;
    if plan.estimate_count() > 0 {
        output::human_stderr(&i18n::point_suggest_sending(lang, plan.estimate_count()));
    }
    let mut report = plan.run(database, &Cancellation::default(), lang)?;
    let interactive = !arguments.yes && !json && io::stdin().is_terminal() && io::stdout().is_terminal();
    let selected = if arguments.yes {
        report
            .suggestions
            .iter_mut()
            .enumerate()
            .filter_map(|(index, row)| {
                row.points?;
                if row.current.is_some() {
                    row.status = Status::Skipped;
                    row.reason = i18n::point_suggest_existing(lang).to_owned();
                    None
                } else {
                    Some(index)
                }
            })
            .collect()
    } else if interactive && !report.suggestions.is_empty() {
        {
            let mut stdout = io::stdout().lock();
            writeln!(stdout, "{}", output::sanitize_terminal_text(&format_review(&report, lang)))?;
            write!(stdout, "{}", i18n::point_suggest_select(lang))?;
            stdout.flush()?;
        }
        let mut selection = String::new();
        io::stdin().read_line(&mut selection)?;
        selected_rows(&selection, report.suggestions.len())
            .ok_or_else(|| AppError::Invalid(i18n::point_suggest_selection_invalid(lang).to_owned()))?
            .into_iter()
            .filter(|&index| report.suggestions[index].points.is_some())
            .collect()
    } else {
        return Ok(Review {
            report,
            selected: Vec::new(),
            interactive: false,
        });
    };
    Ok(Review {
        report,
        selected,
        interactive,
    })
}

fn selected_rows(input: &str, count: usize) -> Option<Vec<usize>> {
    let input = input.trim();
    if input.is_empty() {
        return Some(Vec::new());
    }
    if input.eq_ignore_ascii_case("a") {
        return Some((0..count).collect());
    }
    let row_number = |text: &str| text.trim().parse::<usize>().ok().filter(|number| (1..=count).contains(number));
    let mut rows = BTreeSet::new();
    for item in input.split(',') {
        if let Some((first, last)) = item.split_once('-') {
            let (first, last) = (row_number(first)?, row_number(last)?);
            if first > last {
                return None;
            }
            rows.extend(first - 1..last);
        } else {
            rows.insert(row_number(item)? - 1);
        }
    }
    Some(rows.into_iter().collect())
}

fn finish_review(mut review: Review, store: Option<&mut Store>, actor: &str, json: bool, lang: Lang) -> AppResult<(String, bool, usize)> {
    let applied = store.map_or(0, |store| suggest::apply(store, &mut review.report, &review.selected, actor, lang));
    let failed = review.report.suggestions.iter().any(|row| row.status == Status::Failed);
    let output = if json {
        output::json_line(&review.report)?
    } else if review.interactive {
        if review.selected.is_empty() {
            String::new()
        } else {
            let mut lines = vec![i18n::point_suggest_applied(lang, applied, review.selected.len() - applied)];
            lines.extend(review.selected.iter().filter_map(|&index| {
                let row = &review.report.suggestions[index];
                (row.status != Status::Applied).then(|| format!("{}  {}", row.key, row.reason))
            }));
            lines.join("\n")
        }
    } else {
        format_review(&review.report, lang)
    };
    Ok((output, failed, applied))
}

fn format_review(report: &Report, lang: Lang) -> String {
    if report.suggestions.is_empty() {
        return i18n::point_suggest_empty(lang).to_owned();
    }
    report
        .suggestions
        .iter()
        .enumerate()
        .map(|(index, row)| {
            format!(
                "{}. {}  {}  [{}]  {} — {}",
                index + 1,
                row.key,
                i18n::point_suggest_values(row.current, row.points),
                i18n::point_suggest_source(lang, row.source, row.status),
                output::sanitize_terminal(&row.summary),
                output::sanitize_terminal(&row.reason),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::selected_rows;

    #[test]
    fn selection_supports_ranges_duplicates_all_and_enter() {
        assert_eq!(selected_rows("1, 3-5, 3", 5), Some(vec![0, 2, 3, 4]));
        assert_eq!(selected_rows("a", 3), Some(vec![0, 1, 2]));
        assert_eq!(selected_rows("\n", 3), Some(Vec::new()));
        for invalid in ["3-2", "0", "1,4", "1,", "99999999999999999999"] {
            assert_eq!(selected_rows(invalid, 3), None, "{invalid}");
        }
    }
}
