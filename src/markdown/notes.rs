//! Obsidian note links embedded in Jira descriptions.

use std::collections::BTreeSet;

/// Removes Markdown escapes and punctuation that cannot be part of a note path.
pub fn clean_note_path(path: &str) -> String {
    path.replace('\\', "")
        .trim()
        .trim_end_matches(|character: char| character.is_whitespace() || ".,;:、。）］】」』)]>".contains(character))
        .trim()
        .to_owned()
}

/// Extracts at most five distinct Obsidian URI and wikilink targets.
pub fn extract_note_links(description: &str) -> Vec<String> {
    let mut links = Vec::new();
    let mut seen = BTreeSet::new();
    let mut rest = description;
    while let Some(start) = rest.find("obsidian://open?") {
        let candidate = &rest[start..];
        let end = candidate.find(['\"', '\'', '`', '<', '>', '\n', '\r']).unwrap_or(candidate.len());
        let uri = candidate[..end].replace('\\', "");
        if let Some(file) = file_parameter(&uri) {
            let decoded = percent_decode(file).unwrap_or_else(|| file.to_owned());
            push_link(&mut links, &mut seen, &decoded);
        }
        rest = &candidate[end.min(candidate.len())..];
        if end == candidate.len() {
            break;
        }
    }

    let mut rest = description;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else { break };
        let target = after[..end].split(['|', '#']).next().unwrap_or("");
        push_link(&mut links, &mut seen, target);
        rest = &after[end + 2..];
    }
    links.truncate(5);
    links
}

fn file_parameter(uri: &str) -> Option<&str> {
    let query = uri.split_once('?')?.1;
    let start = query.find("file=")? + "file=".len();
    let value = &query[start..];
    let end = value
        .char_indices()
        .find_map(|(index, character)| {
            if character != '&' {
                return None;
            }
            let tail = &value[index + 1..];
            let key = tail.split_once('=')?.0;
            (!key.is_empty() && key.bytes().all(|byte| byte.is_ascii_alphabetic())).then_some(index)
        })
        .unwrap_or(value.len());
    Some(&value[..end])
}

fn push_link(links: &mut Vec<String>, seen: &mut BTreeSet<String>, value: &str) {
    let path = clean_note_path(value);
    if !path.is_empty() && seen.insert(path.clone()) && links.len() < 5 {
        links.push(path);
    }
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let high = hex(bytes[index + 1])?;
                let low = hex(bytes[index + 2])?;
                out.push(high * 16 + low);
                index += 3;
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

fn hex(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}
