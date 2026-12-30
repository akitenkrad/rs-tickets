//! Terminal-independent command parsing, registration, completion, and history.

use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandId {
    Create,
    Duplicate,
    Transition,
    Priority,
    Due,
    Start,
    Dates,
    Prop,
    Points,
    PointsSuggest,
    Edit,
    Comment,
    SprintAdd,
    SprintMove,
    Backlog,
    SprintNew,
    SprintEdit,
    SprintStart,
    SprintComplete,
    SprintDelete,
    SprintLink,
    SprintUnlink,
    Store,
    StoreAll,
    Inbox,
    Filter,
    Sort,
    View,
    ViewSave,
    Goto,
    SetFooter,
    Set,
    Open,
    Reload,
    Help,
    Quit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandScreen {
    List,
    Detail,
    Sprint,
    Planning,
    Wbs,
    Calendar,
    Settings,
}

/// Command groups in help display order. The index stored in each variant is the order within that group.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CommandGroup {
    Issue(u8),
    Fields(u8),
    Sprint(u8),
    View(u8),
    Ledger(u8),
    General(u8),
}

impl CommandGroup {
    pub(crate) fn heading(self, lang: crate::i18n::Lang) -> &'static str {
        use crate::i18n::Lang::{En, Ja};
        match (self, lang) {
            (Self::Issue(_), En) => "Issue",
            (Self::Issue(_), Ja) => "課題",
            (Self::Fields(_), En) => "Fields",
            (Self::Fields(_), Ja) => "状態と属性",
            (Self::Sprint(_), En) => "Sprint",
            (Self::Sprint(_), Ja) => "スプリント",
            (Self::View(_), En) => "View",
            (Self::View(_), Ja) => "表示",
            (Self::Ledger(_), En) => "Ledger",
            (Self::Ledger(_), Ja) => "台帳",
            (Self::General(_), En) => "General",
            (Self::General(_), Ja) => "全般",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandSpec {
    pub id: CommandId,
    pub group: CommandGroup,
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub usage: &'static str,
    pub screens: &'static [CommandScreen],
}

use CommandScreen::{Calendar, Detail, List, Planning, Settings, Sprint, Wbs};

const ALL: &[CommandScreen] = &[List, Detail, Sprint, Planning, Wbs, Calendar, Settings];
const ISSUES: &[CommandScreen] = &[List, Detail, Sprint, Planning, Wbs];
const TRANSITION: &[CommandScreen] = &[List, Detail, Sprint, Planning, Wbs, Calendar];
const LIST_ONLY: &[CommandScreen] = &[List];
const LIST_CALENDAR: &[CommandScreen] = &[List, Calendar];
const SPRINTS: &[CommandScreen] = &[Sprint, Planning];

pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: CommandId::Create,
        group: CommandGroup::Issue(1),
        name: "create",
        aliases: &["new"],
        usage: "create [type] [summary]",
        screens: LIST_ONLY,
    },
    CommandSpec {
        id: CommandId::Duplicate,
        group: CommandGroup::Issue(2),
        name: "duplicate",
        aliases: &["dup"],
        usage: "duplicate [summary]",
        screens: ISSUES,
    },
    CommandSpec {
        id: CommandId::Transition,
        group: CommandGroup::Fields(1),
        name: "transition",
        aliases: &["st"],
        usage: "transition <status>",
        screens: TRANSITION,
    },
    CommandSpec {
        id: CommandId::Priority,
        group: CommandGroup::Fields(2),
        name: "priority",
        aliases: &["pri"],
        usage: "priority <name|none>",
        screens: ISSUES,
    },
    CommandSpec {
        id: CommandId::Due,
        group: CommandGroup::Fields(3),
        name: "due",
        aliases: &[],
        usage: "due <date|none>",
        screens: ISSUES,
    },
    CommandSpec {
        id: CommandId::Start,
        group: CommandGroup::Fields(4),
        name: "start",
        aliases: &[],
        usage: "start <date|none>",
        screens: ISSUES,
    },
    CommandSpec {
        id: CommandId::Dates,
        group: CommandGroup::Fields(5),
        name: "dates",
        aliases: &[],
        usage: "dates",
        screens: ISSUES,
    },
    CommandSpec {
        id: CommandId::Prop,
        group: CommandGroup::Fields(6),
        name: "prop",
        aliases: &[],
        usage: "prop",
        screens: ISSUES,
    },
    CommandSpec {
        id: CommandId::Points,
        group: CommandGroup::Fields(7),
        name: "points",
        aliases: &[],
        usage: "points <number|none>",
        screens: &[Planning],
    },
    CommandSpec {
        id: CommandId::PointsSuggest,
        group: CommandGroup::Fields(8),
        name: "points suggest",
        aliases: &[],
        usage: "points suggest [all]",
        screens: ISSUES,
    },
    CommandSpec {
        id: CommandId::Edit,
        group: CommandGroup::Issue(3),
        name: "edit",
        aliases: &[],
        usage: "edit",
        screens: &[Detail],
    },
    CommandSpec {
        id: CommandId::Comment,
        group: CommandGroup::Issue(4),
        name: "comment",
        aliases: &[],
        usage: "comment",
        screens: &[Detail],
    },
    CommandSpec {
        id: CommandId::SprintAdd,
        group: CommandGroup::Sprint(1),
        name: "sprint add",
        aliases: &[],
        usage: "sprint add [number]",
        screens: ISSUES,
    },
    CommandSpec {
        id: CommandId::SprintMove,
        group: CommandGroup::Sprint(2),
        name: "sprint move",
        aliases: &[],
        usage: "sprint move",
        screens: &[List, Detail, Sprint, Wbs],
    },
    CommandSpec {
        id: CommandId::Backlog,
        group: CommandGroup::Sprint(3),
        name: "backlog",
        aliases: &[],
        usage: "backlog",
        screens: &[Planning],
    },
    CommandSpec {
        id: CommandId::SprintNew,
        group: CommandGroup::Sprint(4),
        name: "sprint new",
        aliases: &[],
        usage: "sprint new",
        screens: SPRINTS,
    },
    CommandSpec {
        id: CommandId::SprintEdit,
        group: CommandGroup::Sprint(5),
        name: "sprint edit",
        aliases: &[],
        usage: "sprint edit",
        screens: SPRINTS,
    },
    CommandSpec {
        id: CommandId::SprintStart,
        group: CommandGroup::Sprint(6),
        name: "sprint start",
        aliases: &[],
        usage: "sprint start",
        screens: SPRINTS,
    },
    CommandSpec {
        id: CommandId::SprintComplete,
        group: CommandGroup::Sprint(7),
        name: "sprint complete",
        aliases: &[],
        usage: "sprint complete",
        screens: SPRINTS,
    },
    CommandSpec {
        id: CommandId::SprintDelete,
        group: CommandGroup::Sprint(8),
        name: "sprint delete",
        aliases: &[],
        usage: "sprint delete",
        screens: SPRINTS,
    },
    CommandSpec {
        id: CommandId::SprintLink,
        group: CommandGroup::Sprint(9),
        name: "sprint link",
        aliases: &[],
        usage: "sprint link",
        screens: SPRINTS,
    },
    CommandSpec {
        id: CommandId::SprintUnlink,
        group: CommandGroup::Sprint(10),
        name: "sprint unlink",
        aliases: &[],
        usage: "sprint unlink",
        screens: SPRINTS,
    },
    CommandSpec {
        id: CommandId::Store,
        group: CommandGroup::Ledger(1),
        name: "store",
        aliases: &[],
        usage: "store <name>",
        screens: ALL,
    },
    CommandSpec {
        id: CommandId::StoreAll,
        group: CommandGroup::Ledger(2),
        name: "store all",
        aliases: &[],
        usage: "store all",
        screens: ALL,
    },
    CommandSpec {
        id: CommandId::Inbox,
        group: CommandGroup::Ledger(3),
        name: "inbox",
        aliases: &[],
        usage: "inbox",
        screens: ALL,
    },
    CommandSpec {
        id: CommandId::Filter,
        group: CommandGroup::View(1),
        name: "filter",
        aliases: &[],
        usage: "filter",
        screens: LIST_ONLY,
    },
    CommandSpec {
        id: CommandId::Sort,
        group: CommandGroup::View(2),
        name: "sort",
        aliases: &[],
        usage: "sort",
        screens: &[List, Sprint, Planning],
    },
    CommandSpec {
        id: CommandId::View,
        group: CommandGroup::View(3),
        name: "view",
        aliases: &[],
        usage: "view [name]",
        screens: LIST_CALENDAR,
    },
    CommandSpec {
        id: CommandId::ViewSave,
        group: CommandGroup::View(4),
        name: "view save",
        aliases: &[],
        usage: "view save [name]",
        screens: LIST_ONLY,
    },
    CommandSpec {
        id: CommandId::Goto,
        group: CommandGroup::Issue(6),
        name: "goto",
        aliases: &["g"],
        usage: "goto <issue-key>",
        screens: ALL,
    },
    CommandSpec {
        id: CommandId::SetFooter,
        group: CommandGroup::General(2),
        name: "set footer",
        aliases: &[],
        usage: "set footer",
        screens: ALL,
    },
    CommandSpec {
        id: CommandId::Set,
        group: CommandGroup::General(1),
        name: "set",
        aliases: &[],
        usage: "set <item> <value>",
        screens: ALL,
    },
    CommandSpec {
        id: CommandId::Open,
        group: CommandGroup::Issue(5),
        name: "open",
        aliases: &[],
        usage: "open",
        screens: ISSUES,
    },
    CommandSpec {
        id: CommandId::Reload,
        group: CommandGroup::General(3),
        name: "reload",
        aliases: &[],
        usage: "reload",
        screens: ALL,
    },
    CommandSpec {
        id: CommandId::Help,
        group: CommandGroup::General(4),
        name: "help",
        aliases: &["h"],
        usage: "help [command]",
        screens: ALL,
    },
    CommandSpec {
        id: CommandId::Quit,
        group: CommandGroup::General(5),
        name: "q",
        aliases: &["quit"],
        usage: "q",
        screens: ALL,
    },
];

pub fn spec_named(name: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|spec| spec.name == name || spec.aliases.contains(&name))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedCommand {
    pub id: CommandId,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ParseError {
    Empty,
    UnterminatedQuote,
    Unknown { name: String, suggestion: Option<&'static str> },
}

pub fn parse(input: &str) -> Result<ParsedCommand, ParseError> {
    let words = tokenize(input)?;
    if words.is_empty() {
        return Err(ParseError::Empty);
    }
    let mut matched = None;
    for spec in COMMANDS {
        for candidate in std::iter::once(spec.name).chain(spec.aliases.iter().copied()) {
            let candidate_words = candidate.split_whitespace().collect::<Vec<_>>();
            if candidate_words.len() <= words.len()
                && candidate_words.iter().zip(&words).all(|(left, right)| *left == right)
                && matched.is_none_or(|(_, count)| candidate_words.len() > count)
            {
                matched = Some((spec, candidate_words.len()));
            }
        }
    }
    if let Some((spec, command_words)) = matched {
        return Ok(ParsedCommand {
            id: spec.id,
            args: words[command_words..].to_vec(),
        });
    }
    let name = if words.len() > 1
        && COMMANDS
            .iter()
            .any(|spec| spec.name.split_whitespace().next() == Some(words[0].as_str()) && spec.name.contains(' '))
    {
        words[..2].join(" ")
    } else {
        words[0].clone()
    };
    Err(ParseError::Unknown {
        suggestion: closest_name(&name),
        name,
    })
}

fn tokenize(input: &str) -> Result<Vec<String>, ParseError> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for character in input.trim().chars() {
        if escaped {
            current.push(character);
            escaped = false;
        } else if quoted && character == '\\' {
            escaped = true;
        } else if character == '"' {
            quoted = !quoted;
        } else if character.is_whitespace() && !quoted {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
        } else {
            current.push(character);
        }
    }
    if quoted || escaped {
        return Err(ParseError::UnterminatedQuote);
    }
    if !current.is_empty() {
        words.push(current);
    }
    Ok(words)
}

fn closest_name(input: &str) -> Option<&'static str> {
    COMMANDS
        .iter()
        .flat_map(|spec| std::iter::once(spec.name).chain(spec.aliases.iter().copied()))
        .map(|candidate| (candidate, edit_distance(input, candidate)))
        .min_by_key(|(_, distance)| *distance)
        .filter(|(_, distance)| *distance <= 3)
        .map(|(candidate, _)| candidate)
}

fn edit_distance(left: &str, right: &str) -> usize {
    let mut previous = (0..=right.chars().count()).collect::<Vec<_>>();
    for (left_index, left_character) in left.chars().enumerate() {
        let mut current = vec![left_index + 1];
        for (right_index, right_character) in right.chars().enumerate() {
            current.push(
                (previous[right_index + 1] + 1)
                    .min(current[right_index] + 1)
                    .min(previous[right_index] + usize::from(left_character != right_character)),
            );
        }
        previous = current;
    }
    previous[right.chars().count()]
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CompletionValues {
    pub statuses: Vec<String>,
    pub issue_types: Vec<String>,
    pub priorities: Vec<String>,
    pub ledgers: Vec<String>,
    pub sprint_numbers: Vec<String>,
    pub issue_keys: Vec<String>,
    pub views: Vec<String>,
    pub settings: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompletionCandidate {
    pub value: String,
    pub label: String,
}

pub fn complete(input: &str, values: &CompletionValues) -> Vec<CompletionCandidate> {
    let trimmed = input.trim_start();
    let mut candidates = Vec::new();
    let mut seen = BTreeSet::new();
    let needle = trimmed.to_lowercase();
    for candidate in COMMANDS
        .iter()
        .flat_map(|spec| std::iter::once(spec.name).chain(spec.aliases.iter().copied()))
        .filter(|candidate| candidate.starts_with(&needle))
    {
        if seen.insert(candidate.to_owned()) {
            candidates.push(CompletionCandidate {
                value: candidate.to_owned(),
                label: candidate.to_owned(),
            });
        }
    }

    let command = COMMANDS
        .iter()
        .flat_map(|spec| {
            std::iter::once(spec.name)
                .chain(spec.aliases.iter().copied())
                .map(move |name| (spec, name))
        })
        .filter_map(|(spec, name)| {
            let prefix = format!("{name} ");
            trimmed.strip_prefix(&prefix).map(|rest| (spec, name, rest))
        })
        .max_by_key(|(_, name, _)| name.len());
    if let Some((spec, invoked_name, rest)) = command {
        let all = vec!["all".to_owned()];
        let source = match spec.id {
            CommandId::Transition => Some(&values.statuses),
            CommandId::PointsSuggest => Some(&all),
            CommandId::Create => Some(&values.issue_types),
            CommandId::Priority => Some(&values.priorities),
            CommandId::Store => Some(&values.ledgers),
            CommandId::SprintAdd => Some(&values.sprint_numbers),
            CommandId::Goto => Some(&values.issue_keys),
            CommandId::View => Some(&values.views),
            CommandId::Set => Some(&values.settings),
            _ => None,
        };
        let needle = rest.trim_matches('"').to_lowercase();
        if let Some(source) = source {
            for value in source.iter().filter(|value| value.to_lowercase().starts_with(&needle)) {
                let argument = quote(value);
                let completed = format!("{invoked_name} {argument}");
                if seen.insert(completed.clone()) {
                    candidates.push(CompletionCandidate {
                        value: completed,
                        label: value.clone(),
                    });
                }
            }
        }
    }
    candidates
}

fn quote(value: &str) -> String {
    if value.chars().any(char::is_whitespace) {
        format!("\"{}\"", value.replace('"', "\\\""))
    } else {
        value.to_owned()
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct History {
    entries: Vec<String>,
    cursor: Option<usize>,
    draft: String,
}

impl History {
    pub fn push(&mut self, value: &str) {
        if value.trim().is_empty() {
            return;
        }
        if self.entries.last().is_none_or(|last| last != value) {
            self.entries.push(value.to_owned());
        }
        self.cursor = None;
        self.draft.clear();
    }

    pub fn older(&mut self, draft: &str) -> Option<&str> {
        if self.entries.is_empty() {
            return None;
        }
        let index = match self.cursor {
            Some(index) => index.saturating_sub(1),
            None => {
                self.draft = draft.to_owned();
                self.entries.len() - 1
            }
        };
        self.cursor = Some(index);
        self.entries.get(index).map(String::as_str)
    }

    pub fn newer(&mut self) -> Option<&str> {
        let index = self.cursor?;
        if index + 1 < self.entries.len() {
            self.cursor = Some(index + 1);
            return self.entries.get(index + 1).map(String::as_str);
        }
        self.cursor = None;
        Some(&self.draft)
    }

    pub fn reset_navigation(&mut self) {
        self.cursor = None;
        self.draft.clear();
    }
}
