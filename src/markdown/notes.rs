//! Obsidian note links embedded in Jira descriptions.

use std::collections::BTreeSet;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpenableNoteLink {
    pub label: String,
    pub uri: Option<String>,
}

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

/// Extracts description note labels together with the URI used to open them.
pub fn extract_openable_note_links(description: &str, vault_name: Option<&str>) -> Vec<OpenableNoteLink> {
    let mut links = Vec::new();
    let mut seen = BTreeSet::new();
    let mut rest = description;
    while let Some(start) = rest.find("obsidian://open?") {
        let candidate = &rest[start..];
        let end = candidate
            .find(|character: char| character.is_whitespace() || "\"'`<>".contains(character))
            .unwrap_or(candidate.len());
        let uri = trim_uri(&candidate[..end].replace('\\', ""));
        if let Some(file) = file_parameter(&uri) {
            let decoded = percent_decode(file).unwrap_or_else(|| file.to_owned());
            push_openable(&mut links, &mut seen, &decoded, Some(uri));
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
        let path = clean_note_path(target);
        let uri = vault_name.filter(|name| !name.is_empty()).map(|name| {
            format!(
                "obsidian://open?vault={}&file={}",
                percent_encode(name, false),
                percent_encode(&path, true)
            )
        });
        push_openable(&mut links, &mut seen, &path, uri);
        rest = &after[end + 2..];
    }
    links.truncate(5);
    links
}

/// Drops what a Markdown link or the surrounding prose put after the URI: an unbalanced
/// closing parenthesis (`[note](obsidian://...)`) and trailing punctuation.
fn trim_uri(uri: &str) -> String {
    let mut uri = uri.trim_end_matches(|character: char| ".,;:、。）］】」』]".contains(character));
    while uri.ends_with(')') && uri.matches(')').count() > uri.matches('(').count() {
        uri = uri[..uri.len() - 1].trim_end_matches(|character: char| ".,;:、。）］】」』]".contains(character));
    }
    uri.to_owned()
}

fn push_openable(links: &mut Vec<OpenableNoteLink>, seen: &mut BTreeSet<String>, value: &str, uri: Option<String>) {
    let label = clean_note_path(value);
    if !label.is_empty() && seen.insert(label.clone()) && links.len() < 5 {
        links.push(OpenableNoteLink { label, uri });
    }
}

pub(crate) fn percent_encode(value: &str, keep_slash: bool) -> String {
    let mut encoded = String::new();
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') || (keep_slash && *byte == b'/') {
            encoded.push(char::from(*byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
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
