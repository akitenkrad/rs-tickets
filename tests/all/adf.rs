use rs_tickets::markdown::adf::{adf_to_text, find_lossy};
use serde_json::{Value, json};

fn doc(content: Vec<Value>) -> Value {
    json!({"type":"doc","version":1,"content":content})
}
fn txt(text: &str) -> Value {
    json!({"type":"text","text":text})
}
fn marked(text: &str, kind: &str) -> Value {
    json!({"type":"text","text":text,"marks":[{"type":kind}]})
}
fn para(content: Vec<Value>) -> Value {
    json!({"type":"paragraph","content":content})
}

#[test]
fn empty_description_is_empty_text() {
    assert_eq!(adf_to_text(&Value::Null), "");
    assert_eq!(adf_to_text(&json!("")), "");
}

#[test]
fn string_description_is_returned_for_v2_compatible_sites() {
    assert_eq!(adf_to_text(&json!("  h2. 見出し  ")), "h2. 見出し");
}

#[test]
fn paragraphs_and_headings() {
    assert_eq!(
        adf_to_text(&doc(vec![
            json!({"type":"heading","attrs":{"level":2},"content":[txt("設計")]}),
            para(vec![txt("本文である．")])
        ])),
        "## 設計\n\n本文である．"
    );
}

#[test]
fn heading_depth_is_capped_at_six() {
    assert_eq!(
        adf_to_text(&doc(vec![json!({"type":"heading","attrs":{"level":9},"content":[txt("深い")]})])),
        "###### 深い"
    );
}

#[test]
fn marks_become_markdown_syntax() {
    assert_eq!(
        adf_to_text(&doc(vec![para(vec![
            marked("太字", "strong"),
            txt("／"),
            marked("斜体", "em"),
            txt("／"),
            marked("コード", "code"),
            txt("／"),
            marked("打消", "strike")
        ])])),
        "**太字**／*斜体*／`コード`／~~打消~~"
    );
}

#[test]
fn links_use_label_or_autolink_syntax() {
    assert_eq!(
        adf_to_text(&doc(vec![
            para(vec![
                json!({"type":"text","text":"Jira","marks":[{"type":"link","attrs":{"href":"https://example.com"}}]})
            ]),
            para(vec![
                json!({"type":"text","text":"https://example.com","marks":[{"type":"link","attrs":{"href":"https://example.com"}}]})
            ]),
        ])),
        "[Jira](https://example.com)\n\n<https://example.com>"
    );
}

#[test]
fn bullet_and_ordered_lists() {
    let item = |text: &str| json!({"type":"listItem","content":[para(vec![txt(text)])]});
    assert_eq!(
        adf_to_text(&doc(vec![json!({"type":"bulletList","content":[item("あ"),item("い")]})])),
        "- あ\n- い"
    );
    assert_eq!(
        adf_to_text(&doc(vec![json!({"type":"orderedList","content":[item("あ"),item("い")]})])),
        "1. あ\n2. い"
    );
}

#[test]
fn nested_lists_use_two_space_indentation_and_blank_blocks() {
    let inner = json!({"type":"bulletList","content":[{"type":"listItem","content":[para(vec![txt("子")])]}]});
    assert_eq!(
        adf_to_text(&doc(vec![
            json!({"type":"bulletList","content":[{"type":"listItem","content":[para(vec![txt("親")]),inner]}]})
        ])),
        "- 親\n\n  - 子"
    );
}

#[test]
fn task_lists_become_checkboxes() {
    assert_eq!(
        adf_to_text(&doc(vec![json!({"type":"taskList","content":[
            {"type":"taskItem","attrs":{"state":"DONE"},"content":[txt("済み")]},
            {"type":"taskItem","attrs":{"state":"TODO"},"content":[txt("未")]}
        ]})])),
        "- [x] 済み\n- [ ] 未"
    );
}

#[test]
fn code_blocks_use_language_fences() {
    assert_eq!(
        adf_to_text(&doc(vec![
            json!({"type":"codeBlock","attrs":{"language":"js"},"content":[txt("const a = 1;")]})
        ])),
        "```js\nconst a = 1;\n```"
    );
}

#[test]
fn blockquotes_and_rules() {
    assert_eq!(
        adf_to_text(&doc(vec![json!({"type":"blockquote","content":[para(vec![txt("引用")])]})])),
        "> 引用"
    );
    assert_eq!(adf_to_text(&doc(vec![json!({"type":"rule"})])), "---");
}

#[test]
fn panels_become_icon_blockquotes() {
    let output = adf_to_text(&doc(vec![
        json!({"type":"panel","attrs":{"panelType":"warning"},"content":[para(vec![txt("注意")])]}),
    ]));
    assert!(output.starts_with("> "));
    assert!(output.ends_with(" 注意"));
}

#[test]
fn tables_add_a_separator_after_a_header_row() {
    let cell = |kind: &str, text: &str| json!({"type":kind,"content":[para(vec![txt(text)])]});
    assert_eq!(
        adf_to_text(&doc(vec![json!({"type":"table","content":[
            {"type":"tableRow","content":[cell("tableHeader","名"),cell("tableHeader","値")]},
            {"type":"tableRow","content":[cell("tableCell","a"),cell("tableCell","1")]}
        ]})])),
        "| 名 | 値 |\n|---|---|\n| a | 1 |"
    );
}

#[test]
fn headerless_tables_have_no_separator() {
    let cell = |text: &str| json!({"type":"tableCell","content":[para(vec![txt(text)])]});
    assert_eq!(
        adf_to_text(&doc(vec![
            json!({"type":"table","content":[{"type":"tableRow","content":[cell("a"),cell("1")]}]})
        ])),
        "| a | 1 |"
    );
}

#[test]
fn inline_special_nodes() {
    assert_eq!(
        adf_to_text(&doc(vec![
            para(vec![json!({"type":"mention","attrs":{"text":"@akitenkrad"}})]),
            para(vec![json!({"type":"status","attrs":{"text":"進行中"}})]),
            para(vec![json!({"type":"emoji","attrs":{"text":"🔥"}})]),
            para(vec![json!({"type":"inlineCard","attrs":{"url":"https://example.com"}})]),
            para(vec![json!({"type":"media","attrs":{"alt":"図.png"}})]),
        ])),
        "@akitenkrad\n\n[進行中]\n\n🔥\n\nhttps://example.com\n\n[添付: 図.png]"
    );
}

#[test]
fn mentions_do_not_duplicate_at_signs() {
    assert_eq!(
        adf_to_text(&doc(vec![para(vec![json!({"type":"mention","attrs":{"text":"akitenkrad"}})])])),
        "@akitenkrad"
    );
}

#[test]
fn unknown_blocks_preserve_their_content() {
    assert_eq!(
        adf_to_text(&doc(vec![json!({"type":"みたことのないノード","content":[para(vec![txt("中身")])]})])),
        "中身"
    );
}

#[test]
fn malformed_adf_shapes_do_not_panic() {
    // JavaScript 原典の循環参照は serde_json::Value では構築不能なので，壊れた content 形状で失敗時の契約を検査する．
    assert_eq!(adf_to_text(&json!({"type":"doc","content":"broken"})), "");
}

#[test]
fn three_or_more_blank_lines_are_collapsed_to_two() {
    assert_eq!(
        adf_to_text(&doc(vec![
            para(vec![txt("上")]),
            para(vec![]),
            para(vec![]),
            para(vec![]),
            para(vec![txt("下")])
        ])),
        "上\n\n下"
    );
}

#[test]
fn find_lossy_collects_localized_labels() {
    let mut found = find_lossy(&doc(vec![
        json!({"type":"panel","attrs":{"panelType":"info"},"content":[para(vec![txt("注記")])]}),
        para(vec![json!({"type":"mention","attrs":{"text":"@me"}})]),
        json!({"type":"mediaSingle","content":[json!({"type":"media","attrs":{"alt":"図"}})]}),
    ]));
    found.sort();
    let mut expected = vec!["パネル", "メンション", "添付"];
    expected.sort();
    assert_eq!(found, expected);
}

#[test]
fn find_lossy_does_not_collect_lossless_nodes() {
    assert!(find_lossy(&doc(vec![para(vec![txt("ただの本文")]), json!({"type":"rule"})])).is_empty());
}

#[test]
fn find_lossy_tolerates_invalid_inputs() {
    assert!(find_lossy(&Value::Null).is_empty());
    assert!(find_lossy(&json!("文字列")).is_empty());
}

#[test]
fn imported_markdown_appends_lossy_node_types_in_one_comment_line() {
    let value = doc(vec![
        para(vec![txt("本文"), json!({"type":"mention","attrs":{"text":"@demo"}})]),
        json!({"type":"mediaSingle","content":[json!({"type":"media","attrs":{"id":"m1"}})]}),
    ]);
    assert_eq!(
        rs_tickets::markdown::adf::imported_markdown(&value),
        "本文@demo\n\n[添付: m1]\n\n<!-- rs-tickets: imported from Jira; lossy nodes: mention, media -->"
    );
}
