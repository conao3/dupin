use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use dupin_broker::{Permit, Request, Scope, ScopeKey};
use dupin_host_services::exec;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Op, bounded, scope_name};
use crate::Session;
use crate::services::Failure;

const EXEC_MARGIN: Duration = Duration::from_millis(250);
const MAX_INPUTS: usize = 32;
const MAX_INPUT_BYTES: usize = 4 * 1024;
const SCRIPT_PREFIX: &str = "@script:";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExecArgs {
    profile: String,
    #[serde(default)]
    inputs: BTreeMap<String, Value>,
}

impl Session {
    pub(super) fn exec(&self, op: &Op<'_>) -> Result<Value, Failure> {
        match op.method {
            "run" => self.run(op.decode()?, op),
            _ => Err(op.unknown()),
        }
    }

    fn run(&self, args: ExecArgs, op: &Op<'_>) -> Result<Value, Failure> {
        let asker = op.asker;
        let values = inputs(args.inputs)?;
        let (request, script) = match args.profile.strip_prefix(SCRIPT_PREFIX) {
            Some(name) => {
                let name = scope_name(name)?;
                let output = self.declares_output(&ScopeKey::Script(name.clone()));
                (Request::Script { name, output }, true)
            }
            None => (
                Request::Exec {
                    profile: scope_name(&args.profile)?,
                },
                false,
            ),
        };
        let permit = self.permit(&request, asker)?;
        let timeout = op
            .deadline
            .saturating_duration_since(Instant::now())
            .saturating_sub(EXEC_MARGIN)
            .min(exec::DEFAULT_TIMEOUT);
        if timeout.is_zero() {
            return Err(Failure::new(
                "timeout",
                "the call has no time left to run a command",
            ));
        }
        let profile = profile(&permit, script, timeout)?;
        let outcome = self.perform(&permit, asker, || {
            self.bridge
                .services
                .exec
                .run(&profile, &values, asker.ended)
                .map_err(|error| match error {
                    exec::ExecError::InvalidInput { .. }
                    | exec::ExecError::UnknownInput(_)
                    | exec::ExecError::InvalidProfile(_) => Failure::invalid(error.to_string()),
                    exec::ExecError::Unavailable(_) => Failure::new("unavailable", error.to_string()),
                    exec::ExecError::Failed(_) => Failure::new("failed", error.to_string()),
                })
        })?;
        self.release(&permit, asker)?;
        let (code, signal, timed_out) = match outcome.exit {
            exec::Exit::Code(code) => (Some(code), false, false),
            exec::Exit::Signal => (None, true, false),
            exec::Exit::TimedOut => (None, false, true),
            exec::Exit::Cancelled => return Err(Failure::new("cancelled", "the command was cancelled")),
        };
        let mut result = json!({ "code": code, "signal": signal, "timedOut": timed_out });
        if let Some(output) = outcome.output {
            result["stdout"] = output.stdout.into();
            result["stderr"] = output.stderr.into();
            result["truncated"] = output.truncated.into();
        }
        Ok(result)
    }

    fn declares_output(&self, key: &ScopeKey) -> bool {
        self.bridge
            .lock()
            .broker
            .consents(&self.package)
            .iter()
            .any(|(scope, _)| scope.key() == *key && matches!(scope, Scope::Script { output: true, .. }))
    }
}

fn inputs(inputs: BTreeMap<String, Value>) -> Result<BTreeMap<String, exec::Value>, Failure> {
    if inputs.len() > MAX_INPUTS {
        return Err(Failure::invalid(format!("at most {MAX_INPUTS} inputs")));
    }
    let mut values = BTreeMap::new();
    for (name, value) in inputs {
        let value = match value {
            Value::String(text) => {
                bounded(&text, &name, MAX_INPUT_BYTES)?;
                exec::Value::Text(text)
            }
            Value::Number(number) => match number.as_i64() {
                Some(number) => exec::Value::Integer(number),
                None => return Err(Failure::invalid(format!("`{name}` must be a whole number"))),
            },
            _ => {
                return Err(Failure::invalid(format!(
                    "`{name}` must be text or a whole number"
                )));
            }
        };
        values.insert(name, value);
    }
    Ok(values)
}

fn profile(permit: &Permit, script: bool, timeout: Duration) -> Result<exec::Profile, Failure> {
    let unavailable = |error: exec::ExecError| Failure::new("unavailable", error.to_string());
    match permit.scope() {
        Scope::Script { name, output } if script => exec::Profile::new(
            name.as_str(),
            exec::Target::Script(name.to_string()),
            &[],
            BTreeMap::new(),
            exec::Options {
                return_output: *output,
                timeout,
                ..exec::Options::default()
            },
        )
        .map_err(unavailable),
        scope @ Scope::Exec { .. } if !script => {
            let binding = permit
                .binding()
                .ok_or_else(|| Failure::new("failed", "no program was picked for the profile"))?;
            timed_profile(scope, binding, timeout).map_err(unavailable)
        }
        _ => Err(Failure::new("failed", "the permit doesn't name a program")),
    }
}

fn timed_profile(
    scope: &Scope,
    program: &std::path::Path,
    timeout: Duration,
) -> Result<exec::Profile, exec::ExecError> {
    let Scope::Exec {
        name,
        args,
        output,
        ssh_agent,
        output_bytes,
        ..
    } = scope
    else {
        return Err(exec::ExecError::InvalidProfile(
            "the scope doesn't run a program".into(),
        ));
    };
    let inputs = args
        .iter()
        .filter_map(|arg| placeholder(arg))
        .map(|name| {
            (
                name,
                exec::Input {
                    kind: exec::InputKind::Text {
                        max_bytes: MAX_INPUT_BYTES,
                        multiline: false,
                        option_like: false,
                    },
                    required: true,
                },
            )
        })
        .collect();
    let template: Vec<&str> = args.iter().map(String::as_str).collect();
    exec::Profile::new(
        name.as_str(),
        exec::Target::Executable(program.to_path_buf()),
        &template,
        inputs,
        exec::Options {
            return_output: *output,
            ssh_agent: *ssh_agent,
            timeout,
            output_bytes: output_bytes.map_or(exec::DEFAULT_OUTPUT_BYTES, |bytes| bytes as usize),
            ..exec::Options::default()
        },
    )
}

pub(crate) fn placeholder(arg: &str) -> Option<String> {
    let unescaped = arg.replace("{{", "").replace("}}", "");
    let start = unescaped.find('{')?;
    let end = start + unescaped[start..].find('}')?;
    Some(unescaped[start + 1..end].to_owned())
}
