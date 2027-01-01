//! Localize presentation only. Source, paths, backend diagnostics, JSON and
//! generated code must never be passed through a text replacement.
use super::Cli;
use clap::{Parser, ValueEnum, error::ErrorKind};
use std::{env, ffi::OsString, process};

#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
pub(crate) enum Language {
    En,
    #[value(alias = "zh-CN", alias = "zh-Hans")]
    Zh,
}

fn entries(table: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    table.lines().filter_map(|line| line.split_once('\t'))
}

const HELP: &str = include_str!("help.zh.txt");
const LABELS: &str = include_str!("labels.zh.txt");

impl Language {
    pub(crate) fn text(self, label: &'static str) -> &'static str {
        if self == Self::Zh
            && let Some((_, translated)) = entries(LABELS).find(|(key, _)| *key == label)
        {
            return translated;
        }
        label
    }
}

// Clap returns help before constructing Cli, so inspect only the language
// option in that case. Leave validation and all command parsing with Clap.
fn help_language(args: &[OsString]) -> Language {
    let mut args = args.iter().skip(1).take_while(|arg| *arg != "--");
    while let Some(arg) = args.next() {
        let value = if arg == "--lang" {
            args.next().and_then(|arg| arg.to_str())
        } else {
            arg.to_str().and_then(|s| s.strip_prefix("--lang="))
        };
        if let Some(value) = value {
            return Language::from_str(value, false).unwrap_or(Language::En);
        }
    }
    Language::En
}

pub(crate) fn parse() -> Cli {
    let args: Vec<_> = env::args_os().collect();
    Cli::try_parse_from(&args).unwrap_or_else(|error| {
        if matches!(
            error.kind(),
            ErrorKind::DisplayHelp | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
        ) && help_language(&args) == Language::Zh
        {
            let mut help = error.render().to_string();
            for (english, translated) in entries(HELP) {
                help = help.replace(english, translated);
            }
            if error.use_stderr() {
                eprint!("{help}");
            } else {
                print!("{help}");
            }
            process::exit(error.exit_code());
        }
        error.exit()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use std::collections::HashMap;

    #[test]
    fn command_and_option_descriptions_have_translations() {
        for table in [HELP, LABELS] {
            let map = entries(table).collect::<HashMap<_, _>>();
            assert_eq!(
                map.len(),
                table.lines().count(),
                "duplicate or invalid translation"
            );
            assert!(
                map.iter()
                    .all(|(key, value)| !key.is_empty() && !value.is_empty())
            );
        }
        let help = entries(HELP).collect::<HashMap<_, _>>();
        let cli = Cli::command();
        for cmd in std::iter::once(&cli).chain(cli.get_subcommands()) {
            for text in cmd
                .get_about()
                .into_iter()
                .chain(cmd.get_after_help())
                .chain(cmd.get_arguments().filter_map(|arg| arg.get_help()))
            {
                assert!(
                    help.contains_key(text.to_string().as_str()),
                    "Missing translation for {text}"
                );
            }
        }
    }
}
