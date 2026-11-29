use super::{CheckStatus, DoctorCheck, DoctorReport, PresentationLanguageTag as Language};
use std::{collections::BTreeMap, sync::LazyLock};

type Messages = BTreeMap<String, String>;
fn messages(source: &str) -> Messages {
    let catalogue: serde_json::Value = serde_json::from_str(source).expect("embedded catalogue");
    catalogue["messages"]
        .as_object()
        .expect("messages")
        .iter()
        .filter_map(|(key, message)| {
            Some((
                key.strip_prefix("doctor.")?.into(),
                message["forms"]["other"].as_str()?.into(),
            ))
        })
        .collect()
}
static EN: LazyLock<Messages> =
    LazyLock::new(|| messages(include_str!("../../../../resources/i18n/en.json")));
static ZH: LazyLock<Messages> =
    LazyLock::new(|| messages(include_str!("../../../../resources/i18n/zh-CN.json")));

fn label(language: Language, key: &str) -> &str {
    let catalogue = match language {
        Language::En => &EN,
        Language::ZhCn => &ZH,
    };
    catalogue.get(key).map(String::as_str).unwrap_or(key)
}

impl DoctorCheck {
    pub fn title(&self, language: Language) -> &str {
        self.id
            .strip_prefix("tool.")
            .unwrap_or_else(|| label(language, &self.id))
    }
    pub fn status_label(&self, language: Language) -> &str {
        label(
            language,
            match self.status {
                CheckStatus::Available => "available",
                CheckStatus::Failed => "failed",
                CheckStatus::Unsupported => "unsupported",
            },
        )
    }
    pub fn detail(&self, language: Language) -> String {
        let mut line = String::new();
        if self.id.starts_with("audit.") && self.exists == Some(true) {
            line.push_str(label(language, "path_exists"));
            line.push(' ');
        }
        line.push_str(label(language, self.reason));
        if let Some(value) = &self.value {
            line.push_str(" · ");
            line.push_str(value)
        }
        if self.next_step != "none" {
            line.push(' ');
            line.push_str(label(language, self.next_step))
        }
        line.push_str(" [");
        line.push_str(self.reason);
        line.push(']');
        line
    }
}
impl DoctorReport {
    /// Identical text for human CLI output and desktop clipboard. Only fixed labels,
    /// bounded version metadata and language tags are exposed.
    pub fn text(&self, language: Language) -> String {
        use std::fmt::Write;
        let mut text = format!("{}\n", label(language, "title"));
        for check in &self.checks {
            writeln!(
                text,
                "{} — {} · {}",
                check.title(language),
                check.status_label(language),
                check.detail(language)
            )
            .expect("String write");
        }
        text
    }
}
