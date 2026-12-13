use std::fmt::Write as _;

use ael_engine::render::md_cell;
use clap::{Arg, Command, CommandFactory as _};

use crate::{Cli, EXIT_CODES};

/// Render every subcommand, in the order `ael --help` lists them, as Markdown.
pub(super) fn render_commands_markdown() -> String {
    let mut root = Cli::command();
    root.build();
    let mut out = String::from("# Commands\n\n");
    out.push_str(
        "Every `ael` command, in the order `ael --help` lists them. `ael <command> --help` prints the same text.\n",
    );
    out.push_str("\n## Global options\n\nEvery command accepts these.\n\n");
    let globals: Vec<&Arg> = root
        .get_arguments()
        .filter(|arg| arg.is_global_set() && is_listed(arg))
        .collect();
    push_arg_table(&mut out, &globals);
    for sub in root.get_subcommands() {
        push_command(&mut out, sub, "ael");
    }
    out.push_str("\n## Exit codes\n\n| Code | Meaning |\n| --- | --- |\n");
    for (code, meaning) in EXIT_CODES {
        let _ = writeln!(out, "| `{code}` | {} |", md_cell(meaning));
    }
    out
}

fn push_command(out: &mut String, cmd: &Command, parent: &str) {
    if cmd.is_hide_set() || cmd.get_name() == "help" {
        return;
    }
    let path = format!("{parent} {}", cmd.get_name());
    let _ = writeln!(out, "\n## `{path}`\n");
    if let Some(about) = cmd.get_about() {
        let _ = writeln!(out, "{about}\n");
    }
    if let Some(long_about) = cmd.get_long_about() {
        let long_about = long_about.to_string();
        if let Some((_, details)) = long_about.split_once("\n\n") {
            let _ = writeln!(out, "{details}\n");
        }
    }
    let usage = cmd.clone().render_usage().to_string();
    let usage = usage.strip_prefix("Usage: ").unwrap_or(&usage);
    let _ = writeln!(out, "```text\n{usage}\n```");
    let args: Vec<&Arg> = cmd
        .get_arguments()
        .filter(|arg| !arg.is_global_set() && is_listed(arg))
        .collect();
    if !args.is_empty() {
        out.push('\n');
        push_arg_table(out, &args);
    }
    if let Some(after) = cmd.get_after_long_help().or_else(|| cmd.get_after_help()) {
        let _ = writeln!(out, "\n```text\n{after}\n```");
    }
    for sub in cmd.get_subcommands() {
        push_command(out, sub, &path);
    }
}

fn is_listed(arg: &Arg) -> bool {
    !arg.is_hide_set() && !matches!(arg.get_id().as_str(), "help" | "version")
}

fn push_arg_table(out: &mut String, args: &[&Arg]) {
    out.push_str("| Option | Description |\n| --- | --- |\n");
    for arg in args {
        let _ = writeln!(
            out,
            "| `{}` | {} |",
            arg_name(arg),
            md_cell(&arg_description(arg))
        );
    }
}

fn arg_name(arg: &Arg) -> String {
    let value_name = arg
        .get_value_names()
        .and_then(|names| names.first())
        .map_or_else(
            || arg.get_id().as_str().to_ascii_uppercase(),
            ToString::to_string,
        );
    let Some(long) = arg.get_long() else {
        let many = if arg.get_num_args().is_some_and(|n| n.max_values() > 1) {
            "..."
        } else {
            ""
        };
        return if arg.is_required_set() {
            format!("<{value_name}>{many}")
        } else {
            format!("[{value_name}]{many}")
        };
    };
    let flag = match arg.get_short() {
        Some(short) => format!("-{short}, --{long}"),
        None => format!("--{long}"),
    };
    match arg.get_num_args() {
        Some(n) if n.takes_values() && n.min_values() == 0 => format!("{flag} [<{value_name}>]"),
        Some(n) if n.takes_values() => format!("{flag} <{value_name}>"),
        _ => flag,
    }
}

fn arg_description(arg: &Arg) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(help) = arg.get_help() {
        parts.push(help.to_string());
    }
    let values: Vec<String> = arg
        .get_possible_values()
        .iter()
        .filter(|value| !value.is_hide_set())
        .map(|value| format!("`{}`", value.get_name()))
        .collect();
    if !values.is_empty() {
        parts.push(format!("Values: {}", values.join(", ")));
    }
    let takes_values = arg.get_num_args().is_some_and(|n| n.takes_values());
    let defaults: Vec<String> = arg
        .get_default_values()
        .iter()
        .map(|value| format!("`{}`", value.to_string_lossy()))
        .collect();
    if takes_values && !defaults.is_empty() {
        parts.push(format!("Default: {}", defaults.join(", ")));
    }
    if let Some(env) = arg.get_env() {
        parts.push(format!("Env: `{}`", env.to_string_lossy()));
    }
    parts.join(". ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_topic_lists_every_visible_subcommand_with_usage() {
        let markdown = render_commands_markdown();
        let mut root = Cli::command();
        root.build();
        for sub in root
            .get_subcommands()
            .filter(|sub| sub.get_name() != "help")
        {
            let heading = format!("\n## `ael {}`\n", sub.get_name());
            assert!(
                markdown.contains(&heading),
                "missing {heading:?}:\n{markdown}"
            );
        }
        assert!(markdown.contains("\n## `ael hook install`\n"), "{markdown}");
        assert!(
            markdown.contains("```text\nael check [OPTIONS]\n```"),
            "{markdown}"
        );
        assert!(!markdown.contains("## `ael help`"), "{markdown}");
    }

    #[test]
    fn commands_topic_lists_global_options_once_and_skips_hidden_args() {
        let markdown = render_commands_markdown();
        assert_eq!(
            markdown.matches("| `--root <ROOT>` |").count(),
            1,
            "{markdown}"
        );
        assert!(!markdown.contains("| `-h, --help` |"), "{markdown}");
        assert!(!markdown.contains("--max-events"), "{markdown}");
        let (_, setup) = markdown.split_once("## `ael setup`\n").unwrap();
        let (setup, _) = setup.split_once("\n## ").unwrap();
        assert!(setup.contains("| `--mode <MODE>` |"), "{setup}");
        assert_eq!(markdown.matches("| `--mode <").count(), 1, "{markdown}");
    }

    #[test]
    fn commands_topic_prints_each_command_after_help_text() {
        let markdown = render_commands_markdown();
        let mut root = Cli::command();
        root.build();
        let diff = root.find_subcommand("diff").expect("diff subcommand");
        let after = diff
            .get_after_long_help()
            .expect("`ael diff` has after-help text")
            .to_string();
        assert!(
            markdown.contains(&format!("```text\n{after}\n```")),
            "{markdown}"
        );
    }

    #[test]
    fn commands_topic_prints_every_exit_code() {
        let markdown = render_commands_markdown();
        assert!(markdown.contains("\n## Exit codes\n"), "{markdown}");
        for (code, _) in EXIT_CODES {
            assert!(markdown.contains(&format!("| `{code}` |")), "{markdown}");
        }
    }
}
