use std::io::{self, Write as _};
use std::process::ExitCode;

use clap::Parser as _;
use clap::error::ErrorKind;
use rs_tickets::cli::{Cli, Command};
use rs_tickets::commands;
use rs_tickets::error::{AppError, AppResult};
use rs_tickets::i18n::Lang;
use rs_tickets::store::{Store, paths};

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return handle_parse_error(error),
    };
    let json = cli.json;
    let lang = cli.lang;
    match execute(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", error.render(json, lang));
            ExitCode::from(error.exit_code())
        }
    }
}

fn handle_parse_error(error: clap::Error) -> ExitCode {
    if matches!(error.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
        return match error.print() {
            Ok(()) => ExitCode::SUCCESS,
            Err(io_error) => {
                eprintln!("{}", AppError::Io(io_error).render(false, Lang::En));
                ExitCode::from(3)
            }
        };
    }

    let (json, lang) = requested_output();
    let rendered = error.to_string();
    let detail = rendered
        .lines()
        .next()
        .unwrap_or("invalid command-line arguments")
        .trim_start_matches("error: ")
        .to_owned();
    eprintln!("{}", AppError::Invalid(detail).render(json, lang));
    ExitCode::from(1)
}

fn requested_output() -> (bool, Lang) {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let json = args.iter().any(|argument| argument == "--json");
    let japanese = args
        .iter()
        .enumerate()
        .any(|(index, argument)| argument == "--lang=ja" || (argument == "--lang" && args.get(index + 1).is_some_and(|value| value == "ja")));
    (json, if japanese { Lang::Ja } else { Lang::En })
}

fn execute(cli: Cli) -> AppResult<()> {
    let path = paths::database_path(cli.db.as_deref())?;
    if let Command::Tui(arguments) = &cli.command {
        return rs_tickets::tui::run(&path, arguments.jql.clone(), arguments.graphics, cli.lang);
    }
    let mut store = Store::open(&path)?;
    let writes_database = commands::writes_database(&cli.command);
    let output = commands::execute(&mut store, cli.command, &cli.actor, cli.json, cli.lang)?;
    if writes_database && let Err(error) = rs_tickets::snapshot::write_configured(&store) {
        eprintln!("{}", rs_tickets::i18n::snapshot_warning(cli.lang, &error.to_string()));
    }
    writeln!(io::stdout().lock(), "{output}").map_err(AppError::from)
}
