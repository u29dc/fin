use std::time::Instant;

use serde::Serialize;

use fin_sdk::contracts::{EnvelopeMeta, ErrorEnvelope, SuccessEnvelope};

use crate::error::{CliError, ExitCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    Json,
    Toon,
}

#[derive(Debug, Clone, Default)]
pub struct MetaExtras {
    pub count: Option<usize>,
    pub total: Option<usize>,
    pub has_more: Option<bool>,
}

fn elapsed_ms(start: Instant) -> u64 {
    start.elapsed().as_millis() as u64
}

pub fn emit_success<T: Serialize>(
    tool: &str,
    data: &T,
    start: Instant,
    extras: MetaExtras,
    exit_code: ExitCode,
    format: OutputFormat,
) -> ExitCode {
    let mut meta = EnvelopeMeta::new(tool, elapsed_ms(start));
    meta.count = extras.count;
    meta.total = extras.total;
    meta.has_more = extras.has_more;
    let envelope = SuccessEnvelope::new(data, meta);

    match render(&envelope, format) {
        Ok(text) => {
            println!("{text}");
            exit_code
        }
        Err(error) => emit_error(
            tool,
            &CliError::new(
                crate::error::ErrorCode::Runtime,
                format!("failed to serialize success envelope: {error}"),
                "report this bug",
            ),
            start,
            format,
        ),
    }
}

pub fn emit_error(tool: &str, error: &CliError, start: Instant, format: OutputFormat) -> ExitCode {
    let envelope = ErrorEnvelope {
        ok: false,
        error: error.payload(),
        meta: EnvelopeMeta::new(tool, elapsed_ms(start)),
    };

    match render(&envelope, format) {
        Ok(text) => println!("{text}"),
        Err(serialize_error) => {
            let fallback = format!(
                "{{\"ok\":false,\"error\":{{\"code\":\"runtime_error\",\"message\":\"failed to serialize error envelope: {serialize_error}\",\"hint\":\"check stderr for details\"}},\"meta\":{{\"tool\":\"{tool}\",\"elapsed\":{}}}}}",
                elapsed_ms(start)
            );
            println!("{fallback}");
        }
    }

    error.exit_code()
}

fn render<T: Serialize>(value: &T, format: OutputFormat) -> Result<String, String> {
    match format {
        OutputFormat::Json => serde_json::to_string(value).map_err(|error| error.to_string()),
        OutputFormat::Toon => toon_format::encode_default(value).map_err(|error| error.to_string()),
    }
}
