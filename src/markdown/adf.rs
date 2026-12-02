//! Atlassian Document Format to Markdown conversion.

use std::collections::BTreeSet;

use chrono::{Local, TimeZone as _};
use serde_json::Value;

const LOSSY: &[(&str, &str, &str)] = &[
    ("mention", "メンション", "mention"),
    ("media", "添付", "media"),
    ("mediaSingle", "添付", "media"),
    ("mediaGroup", "添付", "media"),
    ("mediaInline", "添付", "media"),
    ("inlineCard", "スマートリンク", "inlineCard"),
    ("blockCard", "スマートリンク", "blockCard"),
    ("embedCard", "埋め込み", "embedCard"),
    ("status", "ステータス", "status"),
    ("date", "日付", "date"),
    ("emoji", "絵文字", "emoji"),
    ("panel", "パネル", "panel"),
    ("expand", "展開ブロック", "expand"),
    ("nestedExpand", "展開ブロック", "expand"),
    ("extension", "拡張マクロ", "extension"),
    ("bodiedExtension", "拡張マクロ", "extension"),
    ("inlineExtension", "拡張マクロ", "extension"),
    ("decisionList", "決定リスト", "decisionList"),
    ("decisionItem", "決定リスト", "decisionList"),
    ("layoutSection", "段組み", "layoutSection"),
];

/// Converts an ADF value (or a legacy string description) to Markdown.
pub fn adf_to_text(description: &Value) -> String {
    if description.is_null() {
        return String::new();
    }
    if let Some(text) = description.as_str() {
        return text.trim().to_owned();
    }
    let mut lines = Vec::new();
    adf_lines(description, 0, &mut lines);
    let trimmed = lines
        .into_iter()
        .map(|line| line.trim_end_matches([' ', '\t']).to_owned())
        .collect::<Vec<_>>();
    collapse_blank_lines(&trimmed).trim().to_owned()
}

/// Returns the same localized lossy-node labels as the JavaScript source.
pub fn find_lossy(node: &Value) -> Vec<&'static str> {
    let mut found = BTreeSet::new();
    collect_lossy_labels(node, &mut found);
    found.into_iter().collect()
}

/// Converts imported ADF and appends the required one-line loss warning.
pub fn imported_markdown(value: &Value) -> String {
    let text = adf_to_text(value);
    let mut found = Vec::new();
    collect_lossy_nodes(value, &mut found);
    if found.is_empty() {
        text
    } else {
        let comment = format!(
            "<!-- rs-tickets: imported from Jira; lossy nodes: {} -->",
            found.into_iter().collect::<Vec<_>>().join(", ")
        );
        if text.is_empty() { comment } else { format!("{text}\n\n{comment}") }
    }
}

fn collect_lossy_labels(node: &Value, found: &mut BTreeSet<&'static str>) {
    let Some(object) = node.as_object() else { return };
    if let Some(kind) = object.get("type").and_then(Value::as_str)
        && let Some((_, label, _)) = LOSSY.iter().find(|(candidate, _, _)| *candidate == kind)
    {
        found.insert(label);
    }
    if let Some(content) = object.get("content").and_then(Value::as_array) {
        for child in content {
            collect_lossy_labels(child, found);
        }
    }
}

fn collect_lossy_nodes(node: &Value, found: &mut Vec<&'static str>) {
    let Some(object) = node.as_object() else { return };
    if let Some(kind) = object.get("type").and_then(Value::as_str)
        && let Some((_, _, node_name)) = LOSSY.iter().find(|(candidate, _, _)| *candidate == kind)
        && !found.contains(node_name)
    {
        found.push(node_name);
    }
    if let Some(content) = object.get("content").and_then(Value::as_array) {
        for child in content {
            collect_lossy_nodes(child, found);
        }
    }
}

fn collapse_blank_lines(lines: &[String]) -> String {
    let mut out = Vec::new();
    let mut blank = false;
    for line in lines {
        if line.is_empty() {
            if !blank {
                out.push(String::new());
            }
            blank = true;
        } else {
            out.push(line.clone());
            blank = false;
        }
    }
    out.join("\n")
}

fn content(node: &Value) -> &[Value] {
    node.get("content").and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn attr<'a>(node: &'a Value, name: &str) -> Option<&'a Value> {
    node.get("attrs").and_then(|attrs| attrs.get(name))
}

fn push_blocks(nodes: &[Value], indent: usize, out: &mut Vec<String>) {
    for (index, child) in nodes.iter().enumerate() {
        if index > 0 {
            out.push(String::new());
        }
        adf_lines(child, indent, out);
    }
}

fn adf_lines(node: &Value, indent: usize, out: &mut Vec<String>) {
    let Some(kind) = node.get("type").and_then(Value::as_str) else { return };
    let pad = "  ".repeat(indent);
    let children = content(node);
    match kind {
        "doc" => push_blocks(children, indent, out),
        "paragraph" => {
            for line in adf_inline(children).split('\n') {
                out.push(format!("{pad}{line}"));
            }
        }
        "heading" => {
            let level = attr(node, "level").and_then(Value::as_u64).unwrap_or(1).min(6) as usize;
            out.push(format!("{pad}{} {}", "#".repeat(level), adf_inline(children)));
        }
        "bulletList" | "orderedList" => {
            for (index, item) in children.iter().enumerate() {
                let marker = if kind == "orderedList" {
                    format!("{}. ", index + 1)
                } else {
                    "- ".to_owned()
                };
                let mut nested = Vec::new();
                push_blocks(content(item), 0, &mut nested);
                for (line_index, line) in nested.into_iter().enumerate() {
                    out.push(format!("{pad}{}{line}", if line_index == 0 { marker.as_str() } else { "  " }));
                }
            }
        }
        "taskList" => {
            for item in children {
                let done = attr(item, "state").and_then(Value::as_str) == Some("DONE");
                let mut nested = vec![adf_inline(
                    &content(item)
                        .iter()
                        .filter(|child| child.get("type").and_then(Value::as_str) != Some("taskList"))
                        .cloned()
                        .collect::<Vec<_>>(),
                )];
                for child in content(item)
                    .iter()
                    .filter(|child| child.get("type").and_then(Value::as_str) == Some("taskList"))
                {
                    adf_lines(child, 0, &mut nested);
                }
                for (index, line) in nested.into_iter().enumerate() {
                    let prefix = if index == 0 { if done { "- [x] " } else { "- [ ] " } } else { "  " };
                    out.push(format!("{pad}{prefix}{line}"));
                }
            }
        }
        "codeBlock" => {
            let language = attr(node, "language").and_then(Value::as_str).unwrap_or("");
            out.push(format!("{pad}```{language}"));
            out.extend(adf_inline(children).split('\n').map(|line| format!("{pad}{line}")));
            out.push(format!("{pad}```"));
        }
        "blockquote" => {
            let mut nested = Vec::new();
            push_blocks(children, 0, &mut nested);
            out.extend(nested.into_iter().map(|line| format!("{pad}> {line}")));
        }
        "panel" => {
            let icon = match attr(node, "panelType").and_then(Value::as_str) {
                Some("info") => "ℹ️",
                Some("tip") => "💡",
                Some("warning") => "⚠️",
                Some("error") => "⛔",
                Some("success") => "✅",
                _ => "📝",
            };
            let mut nested = Vec::new();
            push_blocks(children, 0, &mut nested);
            for (index, line) in nested.into_iter().enumerate() {
                out.push(format!("{pad}> {}{line}", if index == 0 { format!("{icon} ") } else { String::new() }));
            }
        }
        "rule" => out.push(format!("{pad}---")),
        "expand" | "nestedExpand" => {
            let title = attr(node, "title").and_then(Value::as_str).unwrap_or("詳細");
            out.push(format!("{pad}▸ {title}"));
            push_blocks(children, indent + 1, out);
        }
        "table" => {
            for (row_index, row) in children.iter().enumerate() {
                let cells = content(row)
                    .iter()
                    .map(|cell| {
                        let mut nested = Vec::new();
                        push_blocks(content(cell), 0, &mut nested);
                        nested.join(" ").trim().to_owned()
                    })
                    .collect::<Vec<_>>();
                out.push(format!("{pad}| {} |", cells.join(" | ")));
                if row_index == 0
                    && content(row)
                        .iter()
                        .any(|cell| cell.get("type").and_then(Value::as_str) == Some("tableHeader"))
                {
                    out.push(format!("{pad}|{}|", cells.iter().map(|_| "---").collect::<Vec<_>>().join("|")));
                }
            }
        }
        "mediaSingle" | "mediaGroup" => out.push(format!("{pad}{}", {
            let inline = adf_inline(children);
            if inline.is_empty() { "[添付]".to_owned() } else { inline }
        })),
        _ if !children.is_empty() => push_blocks(children, indent, out),
        _ => {
            if let Some(text) = node.get("text").and_then(Value::as_str) {
                out.push(format!("{pad}{text}"));
            }
        }
    }
}

fn adf_inline(nodes: &[Value]) -> String {
    let mut out = String::new();
    for node in nodes {
        let kind = node.get("type").and_then(Value::as_str).unwrap_or("");
        let value = match kind {
            "text" => marked_text(
                node.get("text").and_then(Value::as_str).unwrap_or(""),
                node.get("marks").and_then(Value::as_array),
            ),
            "hardBreak" => "\n".to_owned(),
            "emoji" => attr(node, "text")
                .or_else(|| attr(node, "shortName"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            "mention" => format!(
                "@{}",
                attr(node, "text").and_then(Value::as_str).unwrap_or("user").trim_start_matches('@')
            ),
            "date" => attr(node, "timestamp")
                .and_then(|value| value.as_str().and_then(|value| value.parse::<i64>().ok()).or_else(|| value.as_i64()))
                .and_then(|timestamp| Local.timestamp_millis_opt(timestamp).single())
                .map(|date| format!("{}/{}/{}", date.year(), date.month(), date.day()))
                .unwrap_or_default(),
            "status" => format!("[{}]", attr(node, "text").and_then(Value::as_str).unwrap_or("")),
            "inlineCard" | "blockCard" => attr(node, "url")
                .or_else(|| attr(node, "data").and_then(|data| data.get("url")))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            "media" => format!(
                "[添付: {}]",
                attr(node, "alt").or_else(|| attr(node, "id")).and_then(Value::as_str).unwrap_or("file")
            ),
            _ => adf_inline(content(node)),
        };
        out.push_str(&value);
    }
    out
}

fn marked_text(text: &str, marks: Option<&Vec<Value>>) -> String {
    let mut out = text.to_owned();
    for mark in marks.into_iter().flatten() {
        match mark.get("type").and_then(Value::as_str) {
            Some("code") => out = format!("`{out}`"),
            Some("strong") => out = format!("**{out}**"),
            Some("em") => out = format!("*{out}*"),
            Some("strike") => out = format!("~~{out}~~"),
            Some("link") => {
                if let Some(href) = attr(mark, "href").and_then(Value::as_str) {
                    out = if href == out { format!("<{out}>") } else { format!("[{out}]({href})") };
                }
            }
            _ => {}
        }
    }
    out
}

use chrono::Datelike as _;
