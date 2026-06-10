use fin_sdk::contracts::ErrorPayload;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ErrorCode {
    NotFound,
    NoConfig,
    InvalidConfig,
    NoDatabase,
    Db,
    SchemaMismatch,
    Runtime,
}

impl ErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "NOT_FOUND",
            Self::NoConfig => "NO_CONFIG",
            Self::InvalidConfig => "INVALID_CONFIG",
            Self::NoDatabase => "NO_DATABASE",
            Self::Db => "DB_ERROR",
            Self::SchemaMismatch => "SCHEMA_MISMATCH",
            Self::Runtime => "RUNTIME_ERROR",
        }
    }

    pub const fn is_blocking(self) -> bool {
        matches!(
            self,
            Self::NoConfig | Self::NoDatabase | Self::SchemaMismatch
        )
    }
}

fn normalize_error_code(code: &str) -> String {
    match code {
        "INTERNAL" | "INTERNAL_ERROR" => return "internal_error".to_owned(),
        "RUNTIME_ERROR" => return "runtime_error".to_owned(),
        "SERIALIZATION_ERROR" => return "serialization_error".to_owned(),
        _ => {}
    }

    let mut normalized = String::with_capacity(code.len());
    let mut previous_was_underscore = false;
    for ch in code.chars() {
        if ch == '-' || ch == '_' || ch.is_whitespace() {
            if !previous_was_underscore && !normalized.is_empty() {
                normalized.push('_');
                previous_was_underscore = true;
            }
        } else {
            normalized.extend(ch.to_lowercase());
            previous_was_underscore = false;
        }
    }
    normalized.trim_matches('_').to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum ExitCode {
    Success = 0,
    Runtime = 1,
    Blocked = 2,
}

impl ExitCode {
    pub const fn from_error(code: ErrorCode) -> Self {
        if code.is_blocking() {
            Self::Blocked
        } else {
            Self::Runtime
        }
    }

    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

#[derive(Debug, Clone)]
pub struct CliError {
    pub code: ErrorCode,
    pub message: String,
    pub hint: String,
}

impl CliError {
    pub fn new(code: ErrorCode, message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: hint.into(),
        }
    }

    pub fn payload(&self) -> ErrorPayload {
        ErrorPayload::new(
            normalize_error_code(self.code.as_str()),
            &self.message,
            &self.hint,
        )
    }

    pub const fn exit_code(&self) -> ExitCode {
        ExitCode::from_error(self.code)
    }
}
