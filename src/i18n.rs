//! User-facing English and Japanese messages.

use clap::ValueEnum;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum Lang {
    #[default]
    En,
    Ja,
}

pub fn invalid(lang: Lang, detail: &str) -> String {
    match lang {
        Lang::En => format!("invalid input: {detail}"),
        Lang::Ja => format!("入力が正しくありません: {detail}"),
    }
}

pub fn not_found(lang: Lang, detail: &str) -> String {
    match lang {
        Lang::En => format!("not found: {detail}"),
        Lang::Ja => format!("見つかりません: {detail}"),
    }
}

pub fn missing_fields(lang: Lang, fields: &[String]) -> String {
    match lang {
        Lang::En => format!("missing required fields: {}", fields.join(", ")),
        Lang::Ja => format!("必須項目がありません: {}", fields.join("，")),
    }
}

pub fn hierarchy(lang: Lang, detail: &str) -> String {
    match lang {
        Lang::En => format!("invalid issue hierarchy: {detail}"),
        Lang::Ja => format!("課題の階層が正しくありません: {detail}"),
    }
}

pub fn workflow(lang: Lang, detail: &str) -> String {
    match lang {
        Lang::En => format!("workflow rejected the operation: {detail}"),
        Lang::Ja => format!("ワークフローが操作を拒否しました: {detail}"),
    }
}

pub fn conflict(lang: Lang, key: &str, expected: i64, actual: i64) -> String {
    match lang {
        Lang::En => format!("version conflict for {key}: expected {expected}, found {actual}"),
        Lang::Ja => format!("{key} の版が競合しました: 期待値 {expected}，実際の値 {actual}"),
    }
}

pub fn internal(lang: Lang, detail: &str) -> String {
    match lang {
        Lang::En => format!("internal error: {detail}"),
        Lang::Ja => format!("内部エラー: {detail}"),
    }
}

pub fn home_missing(lang: Lang) -> String {
    match lang {
        Lang::En => "internal error: HOME is not set".to_owned(),
        Lang::Ja => "内部エラー: HOME が設定されていません".to_owned(),
    }
}

pub fn invalid_now(lang: Lang, detail: &str) -> String {
    match lang {
        Lang::En => format!("RS_TICKETS_NOW must be an RFC 3339 timestamp: {detail}"),
        Lang::Ja => format!("RS_TICKETS_NOW は RFC 3339 の時刻で指定してください: {detail}"),
    }
}

pub fn newer_schema(lang: Lang, found: i64, supported: i64) -> String {
    match lang {
        Lang::En => format!("database schema version {found} is newer than supported version {supported}"),
        Lang::Ja => format!("DB のスキーマ版 {found} は対応する版 {supported} より新しいため開けません"),
    }
}

pub fn doctor_report(db: &str, schema_version: i64, integrity: &str, violations: usize, lang: Lang) -> String {
    match lang {
        Lang::En => format!("database: {db}\nschema version: {schema_version}\nintegrity: {integrity}\nforeign key violations: {violations}"),
        Lang::Ja => format!("DB: {db}\nスキーマ版: {schema_version}\n整合性: {integrity}\n外部キー違反: {violations}"),
    }
}
