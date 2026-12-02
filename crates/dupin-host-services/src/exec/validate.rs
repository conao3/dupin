use std::collections::BTreeMap;

use dupin_broker::displayable;

use super::{
    Arg, ExecError, Input, InputKind, MAX_OUTPUT_BYTES, MAX_TEXT_BYTES, MAX_TIMEOUT, Options, Target,
    invalid, valid_name,
};

pub(super) fn inputs(inputs: &BTreeMap<String, Input>) -> Result<(), ExecError> {
    for (input, spec) in inputs {
        if !valid_name(input) {
            return Err(invalid(format!("{input:?} is not a valid input name")));
        }
        match &spec.kind {
            InputKind::Text { max_bytes, .. } if *max_bytes == 0 || *max_bytes > MAX_TEXT_BYTES => {
                return Err(invalid(format!("{input} must allow 1 to 16384 bytes")));
            }
            InputKind::Integer { min, max } if min > max => {
                return Err(invalid(format!("{input} has an empty range")));
            }
            InputKind::Choice(choices)
                if choices.is_empty() || !choices.iter().all(|choice| displayable(choice)) =>
            {
                return Err(invalid(format!(
                    "{input} needs choices without control or invisible formatting characters"
                )));
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn option_values(args: &[Arg], inputs: &BTreeMap<String, Input>) -> Result<(), ExecError> {
    let mut after_separator = false;
    for pair @ [first, _] in args.array_windows() {
        after_separator |= matches!(first, Arg::Literal(text) if text == "--");
        if let [Arg::Literal(option), Arg::Input { prefix, name, .. }] = pair
            && !after_separator
            && option.starts_with('-')
            && option != "-"
            && option != "--"
            && !option.contains('=')
            && prefix.is_empty()
            && !inputs[name].required
        {
            return Err(invalid(format!(
                "{name} is optional, so it cannot follow {option:?} as its own argument: leaving it out \
                 would hand the next argument to that option; write them as one argument, such as \
                 \"{option}={{{name}}}\", or make {name} required"
            )));
        }
    }
    Ok(())
}

pub(super) fn all_used(args: &[Arg], inputs: &BTreeMap<String, Input>) -> Result<(), ExecError> {
    if let Some(unused) = inputs.keys().find(|input| {
        !args
            .iter()
            .any(|arg| matches!(arg, Arg::Input { name, .. } if name == *input))
    }) {
        return Err(invalid(format!("{unused} is not used by the arguments")));
    }
    Ok(())
}

pub(super) fn options(target: &Target, options: &Options) -> Result<(), ExecError> {
    if options.timeout.is_zero() || options.timeout > MAX_TIMEOUT {
        return Err(invalid("the timeout must be between zero and five minutes"));
    }
    if options.output_bytes > MAX_OUTPUT_BYTES {
        return Err(invalid("output is limited to 1 MiB"));
    }
    if matches!(target, Target::Script(_)) && options.ssh_agent {
        return Err(invalid(
            "script commands already run with Dupin's own environment",
        ));
    }
    match (target, &options.working_directory) {
        (Target::Script(_), Some(_)) => {
            return Err(invalid("script commands run in your home folder"));
        }
        (_, Some(directory)) if !directory.is_absolute() => {
            return Err(invalid("the working folder must be absolute"));
        }
        (_, Some(directory)) if !displayable(&directory.to_string_lossy()) => {
            return Err(invalid(
                "the working folder contains control or invisible formatting characters",
            ));
        }
        _ => {}
    }
    Ok(())
}
