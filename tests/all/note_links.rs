use rs_tickets::markdown::notes::{clean_note_path, extract_note_links};

#[test]
fn clean_note_path_removes_markdown_escapes_and_trailing_punctuation() {
    assert_eq!(clean_note_path(r" 設計書/21\_書籍（下書き））。 "), "設計書/21_書籍（下書き");
}

#[test]
fn note_links_decode_uris_extract_wikilinks_deduplicate_and_stop_at_five() {
    let text = r#"obsidian://open?vault=Obsidian&file=%E8%A8%AD%E8%A8%88%E6%9B%B8%2FAlpha%20Note
[[研究/Beta#見出し|別名]] [[研究/Beta]] [[Gamma]] [[Delta]] [[Epsilon]] [[Zeta]]"#;
    assert_eq!(
        extract_note_links(text),
        vec!["設計書/Alpha Note", "研究/Beta", "Gamma", "Delta", "Epsilon"]
    );
}

#[test]
fn note_links_keep_malformed_percent_encoding_without_panicking() {
    assert_eq!(extract_note_links("obsidian://open?vault=Obsidian&file=Bad%ZZPath."), vec!["Bad%ZZPath"]);
}
