use super::{Arg, Input, InputKind, Profile, Target, quote};

impl Profile {
    pub fn describe(&self) -> String {
        let mut lines = vec![self.command_line(), self.environment_line()];
        if self.options.ssh_agent {
            lines.push("SSH_AUTH_SOCK lets it use every key your SSH agent holds.".into());
        }
        lines.push(
            "It runs with your full user access and can use its own credentials, configuration and hooks."
                .into(),
        );
        lines.push(format!(
            "Dupin stops it and its child processes after {} s.",
            self.options.timeout.as_secs_f64()
        ));
        lines.push(self.output_line());
        lines.join("\n")
    }

    fn command_line(&self) -> String {
        let program = match &self.target {
            Target::Executable(path) => crate::display_path(path),
            Target::Script(name) => format!("your script command {name:?}"),
        };
        let args: Vec<_> = self
            .args
            .iter()
            .map(|arg| match arg {
                Arg::Literal(text) => quote(text),
                Arg::Input { prefix, name, suffix } => placeholder(prefix, name, suffix, &self.inputs[name]),
            })
            .collect();
        if args.is_empty() {
            format!("Runs {program} with no arguments.")
        } else {
            format!("Runs {program} with arguments: {}", args.join(" "))
        }
    }

    fn environment_line(&self) -> String {
        let variables = if self.options.ssh_agent {
            "PATH, HOME, TMPDIR, LANG, USER and SSH_AUTH_SOCK"
        } else {
            "PATH, HOME, TMPDIR, LANG and USER"
        };
        match (&self.target, &self.options.working_directory) {
            (Target::Script(_), _) => {
                "Runs in your home folder with Dupin's own environment, as when you run the script from Dupin."
                    .into()
            }
            (_, Some(directory)) => format!(
                "Runs in {} with only {variables} set.",
                crate::display_path(directory)
            ),
            (_, None) => format!("Runs in your home folder with only {variables} set."),
        }
    }

    fn output_line(&self) -> String {
        if self.options.return_output {
            format!(
                "The extension receives the exit status and up to {} KiB of its output.",
                self.options.output_bytes.div_ceil(1024)
            )
        } else {
            "The extension receives only the exit status, not the output.".into()
        }
    }
}

fn placeholder(prefix: &str, name: &str, suffix: &str, input: &Input) -> String {
    let optional = if input.required { "" } else { ", optional" };
    let placeholder = format!("{prefix}‹{name}: {}{optional}›{suffix}", kind(&input.kind));
    if quote(&format!("{prefix}{suffix}x")).starts_with('\'') {
        format!("'{placeholder}'")
    } else {
        placeholder
    }
}

fn kind(kind: &InputKind) -> String {
    match kind {
        InputKind::Text {
            max_bytes,
            multiline,
            option_like,
        } => {
            let mut kind = format!("text up to {max_bytes} bytes");
            if *multiline {
                kind.push_str(" on one or more lines");
            }
            if *option_like {
                kind.push_str(", which may start with - and act as an option");
            }
            kind
        }
        InputKind::Integer { min, max } => format!("whole number {min}–{max}"),
        InputKind::Choice(choices) => format!(
            "one of {}",
            choices
                .iter()
                .map(|choice| quote(choice))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}
