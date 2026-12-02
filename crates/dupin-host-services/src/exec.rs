use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use dupin_broker::displayable;

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
pub const MAX_TIMEOUT: Duration = Duration::from_secs(300);
pub const DEFAULT_OUTPUT_BYTES: usize = 64 * 1024;
pub const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
const MAX_ARGS: usize = 64;
const MAX_ARG_BYTES: usize = 64 * 1024;
const MAX_TEXT_BYTES: usize = 16 * 1024;
const MAX_NAME_BYTES: usize = 64;
const SCRIPT_PREFIX: &str = "@script:";
const MINIMAL_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
const PASSED_VARIABLES: [&str; 4] = ["HOME", "TMPDIR", "LANG", "USER"];
const SSH_AGENT_VARIABLE: &str = "SSH_AUTH_SOCK";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecError {
    InvalidProfile(String),
    UnknownInput(String),
    InvalidInput { input: String, problem: String },
    Unavailable(String),
    Failed(String),
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidProfile(problem) => write!(f, "Invalid command profile: {problem}."),
            Self::UnknownInput(input) => write!(f, "The command has no input named {input:?}."),
            Self::InvalidInput { input, problem } => write!(f, "{input}: {problem}."),
            Self::Unavailable(problem) | Self::Failed(problem) => f.write_str(problem),
        }
    }
}

impl std::error::Error for ExecError {}

fn invalid(problem: impl Into<String>) -> ExecError {
    ExecError::InvalidProfile(problem.into())
}

fn valid_name(name: &str) -> bool {
    (1..=MAX_NAME_BYTES).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Executable(PathBuf),
    Script(String),
}

impl Target {
    pub fn parse(text: &str) -> Result<Self, ExecError> {
        if !displayable(text) {
            return Err(invalid(
                "the target contains control or invisible formatting characters",
            ));
        }
        if let Some(name) = text.strip_prefix(SCRIPT_PREFIX) {
            if name.is_empty() || name.len() > 255 || name.starts_with('.') || name.contains('/') {
                return Err(invalid("a script target names one file in the scripts folder"));
            }
            return Ok(Self::Script(name.into()));
        }
        let path = PathBuf::from(text);
        if !path.is_absolute() {
            return Err(invalid("the executable path must be absolute"));
        }
        Ok(Self::Executable(path))
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Executable(path) => path.display().fmt(f),
            Self::Script(name) => write!(f, "{SCRIPT_PREFIX}{name}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputKind {
    Text {
        max_bytes: usize,
        multiline: bool,
        option_like: bool,
    },
    Integer {
        min: i64,
        max: i64,
    },
    Choice(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub kind: InputKind,
    pub required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Integer(i64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Arg {
    Literal(String),
    Input {
        prefix: String,
        name: String,
        suffix: String,
    },
}

fn parse_arg(text: &str, inputs: &BTreeMap<String, Input>) -> Result<Arg, ExecError> {
    if !displayable(text) {
        return Err(invalid(format!(
            "{text:?} contains control or invisible formatting characters"
        )));
    }
    let mut prefix = String::new();
    let mut suffix = String::new();
    let mut name = None;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        let out = if name.is_some() { &mut suffix } else { &mut prefix };
        match ch {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push('}');
            }
            '{' if name.is_none() => {
                let mut placeholder = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(ch) => placeholder.push(ch),
                        None => return Err(invalid(format!("unclosed placeholder in {text:?}"))),
                    }
                }
                if !inputs.contains_key(&placeholder) {
                    return Err(invalid(format!("{{{placeholder}}} is not a declared input")));
                }
                name = Some(placeholder);
            }
            '{' => return Err(invalid(format!("{text:?} has more than one placeholder"))),
            '}' => {
                return Err(invalid(format!(
                    "unmatched }} in {text:?}; write }}}} for a brace"
                )));
            }
            ch => out.push(ch),
        }
    }
    Ok(match name {
        Some(name) => Arg::Input { prefix, name, suffix },
        None => Arg::Literal(prefix),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub working_directory: Option<PathBuf>,
    pub timeout: Duration,
    pub output_bytes: usize,
    pub return_output: bool,
    pub ssh_agent: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            working_directory: None,
            timeout: DEFAULT_TIMEOUT,
            output_bytes: DEFAULT_OUTPUT_BYTES,
            return_output: false,
            ssh_agent: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    name: String,
    target: Target,
    args: Vec<Arg>,
    inputs: BTreeMap<String, Input>,
    options: Options,
}

impl Profile {
    pub fn new(
        name: &str,
        target: Target,
        template: &[&str],
        inputs: BTreeMap<String, Input>,
        options: Options,
    ) -> Result<Self, ExecError> {
        if !valid_name(name) {
            return Err(invalid(
                "names use 1–64 lowercase letters, digits, hyphens or underscores",
            ));
        }
        if template.len() > MAX_ARGS {
            return Err(invalid("at most 64 arguments are allowed"));
        }
        validate::inputs(&inputs)?;
        let args = template
            .iter()
            .map(|arg| parse_arg(arg, &inputs))
            .collect::<Result<Vec<_>, _>>()?;
        validate::option_values(&args, &inputs)?;
        validate::all_used(&args, &inputs)?;
        validate::options(&target, &options)?;
        Ok(Self {
            name: name.into(),
            target,
            args,
            inputs,
            options,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn target(&self) -> &Target {
        &self.target
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    pub fn bind(&self, values: &BTreeMap<String, Value>) -> Result<Vec<String>, ExecError> {
        if let Some(unknown) = values.keys().find(|name| !self.inputs.contains_key(*name)) {
            return Err(ExecError::UnknownInput(unknown.clone()));
        }
        let mut argv = Vec::with_capacity(self.args.len());
        let mut after_separator = false;
        for arg in &self.args {
            match arg {
                Arg::Literal(text) => {
                    after_separator |= text == "--";
                    argv.push(text.clone());
                }
                Arg::Input { prefix, name, suffix } => {
                    let input = &self.inputs[name];
                    let Some(value) = values.get(name) else {
                        if input.required {
                            return Err(problem(name, "a value is required"));
                        }
                        continue;
                    };
                    let starts_argument = prefix.is_empty() && !after_separator;
                    let value = render(name, input, value, starts_argument)?;
                    argv.push(format!("{prefix}{value}{suffix}"));
                }
            }
        }
        if argv.iter().map(String::len).sum::<usize>() > MAX_ARG_BYTES {
            return Err(problem("arguments", "longer than 64 KiB in total"));
        }
        Ok(argv)
    }

    pub fn prepare(
        &self,
        values: &BTreeMap<String, Value>,
        scripts: &impl Scripts,
    ) -> Result<Launch, ExecError> {
        let args = self.bind(values)?;
        let (program, environment) = match &self.target {
            Target::Script(name) => (
                scripts.resolve(name, &args).map_err(ExecError::Unavailable)?,
                Environment::Inherited,
            ),
            Target::Executable(path) => {
                let metadata = std::fs::metadata(path)
                    .map_err(|error| ExecError::Unavailable(format!("{}: {error}", path.display())))?;
                if !metadata.is_file() || metadata.permissions().mode() & 0o111 == 0 {
                    return Err(ExecError::Unavailable(format!(
                        "{} is not an executable file",
                        path.display()
                    )));
                }
                let mut environment = minimal_environment();
                if self.options.ssh_agent {
                    environment.extend(passed(SSH_AGENT_VARIABLE));
                }
                (path.clone(), Environment::Minimal(environment))
            }
        };
        Ok(Launch {
            program,
            args,
            working_directory: self.options.working_directory.clone(),
            environment,
            timeout: self.options.timeout,
            output_bytes: if self.options.return_output {
                self.options.output_bytes
            } else {
                0
            },
        })
    }
}

fn problem(input: &str, problem: &str) -> ExecError {
    ExecError::InvalidInput {
        input: input.into(),
        problem: problem.into(),
    }
}

fn render(name: &str, input: &Input, value: &Value, starts_argument: bool) -> Result<String, ExecError> {
    match (&input.kind, value) {
        (
            InputKind::Text {
                max_bytes,
                multiline,
                option_like,
            },
            Value::Text(text),
        ) => {
            if text.len() > *max_bytes {
                return Err(problem(name, &format!("longer than {max_bytes} bytes")));
            }
            if text
                .chars()
                .any(|ch| ch.is_control() && ch != '\t' && !(*multiline && ch == '\n'))
            {
                return Err(problem(name, "contains control characters"));
            }
            if starts_argument && !option_like && text.starts_with('-') {
                return Err(problem(name, "cannot start with -"));
            }
            Ok(text.clone())
        }
        (InputKind::Integer { min, max }, Value::Integer(number)) => {
            if number < min || number > max {
                return Err(problem(name, &format!("must be between {min} and {max}")));
            }
            if starts_argument && *number < 0 {
                return Err(problem(
                    name,
                    "cannot be negative here, where it would read as an option",
                ));
            }
            Ok(number.to_string())
        }
        (InputKind::Choice(choices), Value::Text(text)) => choices
            .iter()
            .find(|choice| *choice == text)
            .cloned()
            .ok_or_else(|| problem(name, "is not one of the allowed choices")),
        (InputKind::Integer { .. }, _) => Err(problem(name, "must be a whole number")),
        _ => Err(problem(name, "must be text")),
    }
}

fn quote(text: &str) -> String {
    if !text.is_empty()
        && text
            .chars()
            .all(|ch| ch.is_alphanumeric() || "-_./:=,+@%".contains(ch))
    {
        text.into()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

pub fn minimal_environment() -> Vec<(String, OsString)> {
    let mut environment = vec![("PATH".to_owned(), OsString::from(MINIMAL_PATH))];
    environment.extend(PASSED_VARIABLES.iter().filter_map(|name| passed(name)));
    environment
}

fn passed(name: &str) -> Option<(String, OsString)> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(|value| (name.to_owned(), value))
}

pub trait Scripts {
    fn resolve(&self, name: &str, args: &[String]) -> Result<PathBuf, String>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Environment {
    Minimal(Vec<(String, OsString)>),
    Inherited,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub working_directory: Option<PathBuf>,
    pub environment: Environment,
    pub timeout: Duration,
    pub output_bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    Signal,
    TimedOut,
    Cancelled,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Captured {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub exit: Exit,
    pub output: Captured,
}

pub trait Spawn {
    fn spawn(&self, launch: &Launch, cancel: &AtomicBool) -> Result<Completion, String>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub exit: Exit,
    pub output: Option<Output>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
}

pub fn run(
    profile: &Profile,
    values: &BTreeMap<String, Value>,
    scripts: &impl Scripts,
    spawner: &impl Spawn,
    cancel: &AtomicBool,
) -> Result<Outcome, ExecError> {
    let launch = profile.prepare(values, scripts)?;
    let completion = spawner.spawn(&launch, cancel).map_err(ExecError::Failed)?;
    let output = profile.options.return_output.then(|| {
        let limit = launch.output_bytes;
        let mut captured = completion.output;
        let truncated = captured.truncated || captured.stdout.len() > limit || captured.stderr.len() > limit;
        captured.stdout.truncate(limit);
        captured.stderr.truncate(limit);
        Output {
            stdout: String::from_utf8_lossy_owned(captured.stdout),
            stderr: String::from_utf8_lossy_owned(captured.stderr),
            truncated,
        }
    });
    Ok(Outcome {
        exit: completion.exit,
        output,
    })
}

mod describe;
mod validate;

#[cfg(test)]
mod tests;
