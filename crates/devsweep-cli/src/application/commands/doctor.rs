use super::super::{
    cli::Cli,
    output::{ApplicationError, OutputSink, ResultFormat, write_json},
};
use crate::i18n::Locale;
use devsweep_core::{doctor::diagnose, presentation_settings::PresentationLanguageTag};

pub(super) fn run(cli: &Cli, locale: Locale) -> Result<(), ApplicationError> {
    let language = match locale {
        Locale::En => PresentationLanguageTag::En,
        Locale::ZhCn => PresentationLanguageTag::ZhCn,
    };
    let report = diagnose(language);
    let mut sink = OutputSink::open(None)?;
    if cli.result_format() == ResultFormat::Human {
        sink.write_all(report.text(language).as_bytes())
            .map_err(|error| ApplicationError::failed("output_write_failed", error.to_string()))
    } else {
        write_json(
            &mut sink,
            &serde_json::json!({
                "schema_version": 1, "command": "doctor", "outcome": "succeeded",
                "data": report, "warnings": [], "error": null
            }),
        )
    }
}
