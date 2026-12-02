use std::borrow::Cow;
use std::fmt;
use std::ops::Deref;

use serde::{Deserialize, Serialize};

const MAX_TEXT_BYTES: usize = 1024;
const MAX_LABEL_BYTES: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Diagnostic(#[serde(deserialize_with = "Details::bounded")] Box<Details>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Details {
    pub code: Cow<'static, str>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
}

impl Deref for Diagnostic {
    type Target = Details;

    fn deref(&self) -> &Details {
        &self.0
    }
}

impl Diagnostic {
    pub fn new(code: impl Into<Cow<'static, str>>, message: impl Into<String>) -> Self {
        Self(Box::new(Details {
            code: code.into(),
            message: one_line(message.into(), MAX_TEXT_BYTES),
            file: None,
            field: None,
            line: None,
            column: None,
            hint: None,
            cause: None,
        }))
    }

    pub fn file(mut self, file: impl Into<String>) -> Self {
        self.0.file = Some(one_line(file.into(), MAX_LABEL_BYTES));
        self
    }

    pub fn field(mut self, field: impl Into<String>) -> Self {
        self.0.field = Some(one_line(field.into(), MAX_LABEL_BYTES));
        self
    }

    pub fn at(mut self, line: u32, column: u32) -> Self {
        self.0.line = Some(line);
        self.0.column = Some(column);
        self
    }

    pub(crate) fn cause(mut self, cause: impl Into<String>) -> Self {
        self.0.cause = Some(one_line(cause.into(), MAX_LABEL_BYTES));
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.0.hint = Some(one_line(hint.into(), MAX_TEXT_BYTES));
        self
    }
}

impl Details {
    fn bounded<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Box<Details>, D::Error> {
        let details = Details::deserialize(deserializer)?;
        let code = if is_code(&details.code) {
            details.code
        } else {
            Cow::Borrowed("invalid-diagnostic")
        };
        let mut diagnostic = Diagnostic::new(code, details.message);
        if let Some(file) = details.file {
            diagnostic = diagnostic.file(file);
        }
        if let Some(field) = details.field {
            diagnostic = diagnostic.field(field);
        }
        diagnostic.0.line = details.line;
        diagnostic.0.column = details.column;
        if let Some(hint) = details.hint {
            diagnostic = diagnostic.hint(hint);
        }
        if let Some(cause) = details.cause.filter(|cause| is_code(cause)) {
            diagnostic = diagnostic.cause(cause);
        }
        Ok(diagnostic.0)
    }
}

fn is_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 64
        && code
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn one_line(text: String, max: usize) -> String {
    if text.len() <= max && !text.chars().any(char::is_control) {
        return text;
    }
    const ELLIPSIS: &str = "…";
    let mut line = String::with_capacity(max);
    let mut escaped = String::new();
    for ch in text.chars() {
        escaped.clear();
        if ch.is_control() {
            escaped.extend(ch.escape_default());
        } else {
            escaped.push(ch);
        }
        if line.len() + escaped.len() > max - ELLIPSIS.len() {
            line.push_str(ELLIPSIS);
            return line;
        }
        line.push_str(&escaped);
    }
    line
}

impl Diagnostic {
    pub fn for_log(&self) -> impl fmt::Display + '_ {
        fmt::from_fn(move |f| {
            f.write_str(&self.code)?;
            match (self.line, self.column) {
                (Some(line), Some(column)) => write!(f, " at line {line}, column {column}"),
                (Some(line), None) => write!(f, " at line {line}"),
                _ => Ok(()),
            }
        })
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            f.write_str(file)?;
            if let Some(line) = self.line {
                write!(f, ":{line}")?;
                if let Some(column) = self.column {
                    write!(f, ":{column}")?;
                }
            }
            f.write_str(": ")?;
        }
        if let Some(field) = &self.field {
            write!(f, "`{field}` ")?;
        }
        f.write_str(&self.message)
    }
}

impl std::error::Error for Diagnostic {}
