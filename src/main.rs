use std::ffi::OsString;
use std::io::{self, Write as _};
use std::process::ExitCode;

use clap::FromArgMatches as _;
use clap::error::ErrorKind;
use rs_tickets::cli::{Cli, Command, ImportCommand, PointsCommand, StoreCommand, SyncCommand};
use rs_tickets::commands;
use rs_tickets::error::{AppError, AppResult};
use rs_tickets::i18n::Lang;
use rs_tickets::output;
use rs_tickets::store::{LedgerNames, Store, git_sync, ledger, selection};

fn main() -> ExitCode {
    let cli = match Cli::command_with_help()
        .try_get_matches()
        .and_then(|mut matches| Cli::from_arg_matches_mut(&mut matches))
    {
        Ok(cli) => cli,
        Err(error) => return handle_parse_error(error),
    };
    let json = cli.json;
    let lang = cli.lang;
    match execute(cli) {
        Ok(code) => code,
        Err(error) => {
            print_error(&error.render(json, lang), json);
            ExitCode::from(error.exit_code())
        }
    }
}

fn handle_parse_error(error: clap::Error) -> ExitCode {
    if matches!(error.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
        return match error.print() {
            Ok(()) => ExitCode::SUCCESS,
            Err(io_error) => {
                output::human_stderr(&AppError::Io(io_error).render(false, Lang::En));
                ExitCode::from(3)
            }
        };
    }

    if error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand && std::env::args_os().len() == 1 {
        let _ = io::stderr().write_all(b"invalid input: ").and_then(|()| error.print());
        return ExitCode::from(1);
    }

    let (json, lang) = requested_output();
    let rendered = error.to_string();
    let detail = rendered
        .lines()
        .next()
        .unwrap_or("invalid command-line arguments")
        .trim_start_matches("error: ")
        .to_owned();
    print_error(&AppError::Invalid(detail).render(json, lang), json);
    ExitCode::from(1)
}

fn print_error(rendered: &str, json: bool) {
    if json {
        eprintln!("{rendered}");
    } else {
        output::human_stderr(rendered);
    }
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

fn execute(mut cli: Cli) -> AppResult<ExitCode> {
    if let Command::Import(arguments) = &cli.command
        && let ImportCommand::Formats { format } = &arguments.command
    {
        return print(&commands::import_formats(format.as_deref(), cli.json, cli.lang)?, cli.json);
    }
    if let Command::Store(arguments) = &cli.command {
        let output = match &arguments.command {
            StoreCommand::Init { name, from, remote } => {
                commands::store_init(name, from.as_deref(), remote.as_deref(), &cli.actor, cli.json, cli.lang)?
            }
            StoreCommand::Clone { name, url } => commands::store_clone(name, url, cli.json, cli.lang)?,
            StoreCommand::List => commands::store_list(selection::select(cli.db.as_deref(), cli.store.as_deref(), None), cli.json, cli.lang)?,
            StoreCommand::Default { name } => commands::store_default(name, cli.json, cli.lang)?,
            StoreCommand::Remove { name } => commands::store_remove(name, cli.json, cli.lang)?,
            StoreCommand::Which => {
                let chosen = selection::select(cli.db.as_deref(), cli.store.as_deref(), None)?;
                commands::store_which(&chosen, cli.json, cli.lang)?
            }
        };
        return print(&output, cli.json);
    }
    if commands::wants_all_stores(&cli.command) {
        if cli.db.is_some() || cli.store.is_some() {
            return Err(AppError::Invalid(
                "--all-stores reads every registered ledger and cannot be used with --db or --store".to_owned(),
            ));
        }
        return print(&commands::all_stores(&cli.command, cli.json, cli.lang)?, cli.json);
    }
    if let Command::Sprint(arguments) = &cli.command
        && commands::wants_sprint_group(&arguments.command)
    {
        let Command::Sprint(arguments) = cli.command else { unreachable!() };
        let (report, failed) = commands::execute_group(
            arguments.command,
            cli.db.is_some() || cli.store.is_some(),
            &cli.actor,
            cli.json,
            cli.lang,
            |name, store| {
                commit_and_sync(store, &["--store".into(), name.into()], cli.lang);
                if let Err(error) = rs_tickets::snapshot::write_configured(store) {
                    output::human_stderr(&rs_tickets::i18n::snapshot_warning(cli.lang, &error.to_string()));
                }
            },
        )?;
        if failed && !cli.json {
            output::human_stderr(&report);
        } else {
            write_stdout(&report, cli.json)?;
        }
        return Ok(if failed { ExitCode::from(1) } else { ExitCode::SUCCESS });
    }
    // A key with a ledger name (`work:TASK-12`) chooses the ledger before the other stages (05 §9.3).
    let key_store = commands::take_ledger_names(&mut cli.command)?;
    let chosen = selection::select(cli.db.as_deref(), cli.store.as_deref(), key_store.as_deref())?;
    let path = chosen.database.clone();
    if let Command::Config(arguments) = &cli.command {
        return print(&commands::config(&path, &arguments.command, cli.json, cli.lang)?, cli.json);
    }
    // The ledger's name and the default one, for the snapshot and the notes (05 §9.5). The
    // registry was read to choose a ledger; a single file (`--db`, `RS_TICKETS_DB`, or no ledger at
    // all) does not read it.
    let names = LedgerNames::new(
        chosen.store.clone(),
        match &chosen.store {
            Some(_) => ledger::read_registry().ok().and_then(|registry| registry.default),
            None => None,
        },
    );
    if let Command::Points(arguments) = &cli.command
        && let PointsCommand::Suggest(arguments) = &arguments.command
    {
        let selector: Vec<OsString> = match &chosen.store {
            Some(name) => vec!["--store".into(), name.into()],
            None => vec!["--db".into(), path.clone().into_os_string()],
        };
        let (report, failed) = commands::suggest_points(&path, arguments, &cli.actor, cli.json, cli.lang, names, |store| {
            commit_and_sync(store, &selector, cli.lang);
            if let Err(error) = rs_tickets::snapshot::write_configured(store) {
                output::human_stderr(&rs_tickets::i18n::snapshot_warning(cli.lang, &error.to_string()));
            }
        })?;
        if !report.is_empty() {
            write_stdout(&report, cli.json)?;
        }
        return Ok(if failed { ExitCode::from(1) } else { ExitCode::SUCCESS });
    }
    if let Command::Sync(arguments) = &cli.command {
        match arguments.command {
            None if arguments.background => {
                // The outcome is in local/sync.log and sync-state.json; nobody reads the output.
                if arguments.import_inbox {
                    let _ = git_sync::sync_importing_inbox(&path, &cli.actor, true, &names);
                } else {
                    let _ = git_sync::sync(&path, &cli.actor, true, &names);
                }
                return Ok(ExitCode::SUCCESS);
            }
            None => {
                let report = git_sync::sync(&path, &cli.actor, false, &names)?;
                announce_rekeys(&report.rekeyed);
                return print(&commands::sync_report(&report, cli.json, cli.lang)?, cli.json);
            }
            Some(SyncCommand::Rebuild) => {
                // The database being replaced is not opened through the store: it may be broken.
                let output = commands::sync_rebuild(&path, cli.json, cli.lang)?;
                return print(&output, cli.json);
            }
            Some(SyncCommand::Verify) => commands::warn_verified_head(&path, cli.lang)?,
            Some(SyncCommand::Status) => {}
        }
    } else if !matches!(cli.command, Command::Tui(_))
        && let Some(root) = ledger::root_of_database(&path)
        && let Some(failure) = git_sync::current_failure(&root)
    {
        output::human_stderr(&rs_tickets::i18n::sync_failing_warning(cli.lang, &failure.at, &failure.message));
    }
    if !matches!(cli.command, Command::Tui(_) | Command::Sync(_))
        && let Some(root) = ledger::root_of_database(&path)
    {
        let renumbered = git_sync::take_unannounced_rekeys(&root);
        if renumbered > 0 {
            output::human_stderr(&rs_tickets::i18n::rekeys_announcement(cli.lang, renumbered));
        }
    }
    if let Command::Tui(arguments) = &cli.command {
        let ledgers = match &chosen.store {
            Some(current) => rs_tickets::tui::app::TuiLedgers::from_registry(current, &ledger::read_registry()?),
            None => rs_tickets::tui::app::TuiLedgers::default(),
        };
        rs_tickets::tui::run(&path, arguments.jql.clone(), arguments.graphics, cli.lang, ledgers)?;
        return Ok(ExitCode::SUCCESS);
    }
    let mut store = Store::open(&path)?;
    store.set_names(names);
    if let Command::Sync(arguments) = &cli.command {
        if matches!(arguments.command, Some(SyncCommand::Status)) {
            let report = git_sync::status(&store)?;
            return print(&commands::sync_status_report(&report, cli.json, cli.lang)?, cli.json);
        }
        let (output, same) = commands::sync_verify(&store, cli.json, cli.lang)?;
        write_stdout(&output, cli.json)?;
        return Ok(if same { ExitCode::SUCCESS } else { ExitCode::from(1) });
    }
    // How a background sync finds this ledger again: by its name, whichever stage chose it.
    let selector: Vec<OsString> = match &chosen.store {
        Some(name) => vec!["--store".into(), name.into()],
        None => vec!["--db".into(), path.clone().into_os_string()],
    };
    let writes_database = commands::writes_database(&cli.command);
    if writes_database && let Some(root) = store.ledger_root().map(std::path::Path::to_owned) {
        let inbox_manages_fetch = matches!(
            &cli.command,
            Command::Import(arguments) if matches!(arguments.command, ImportCommand::Inbox(_))
        );
        if commands::creates_numbered_entity(&cli.command) && !inbox_manages_fetch {
            git_sync::fetch_before_create(&mut store);
        }
        // Renumbering is a write: only writing commands (and sync) make it, after the import of
        // opening the ledger (05 §6.2). Its failure does not stop the command.
        match store.rekey_losers(&cli.actor) {
            Ok(rekeyed) => {
                announce_rekeys(&rekeyed);
                git_sync::record_rekeys(&root, &rekeyed, false);
            }
            Err(error) => git_sync::append_log(&root, "rekey-failed", &error.to_string()),
        }
    }
    let verbatim_stdout = cli.json || commands::stdout_is_machine_readable(&cli.command);
    let result = commands::execute(&mut store, cli.command, &cli.actor, cli.json, cli.lang);
    // Whatever the command returned, what it wrote to the ledger's log is committed and synced.
    commit_and_sync(&mut store, &selector, cli.lang);
    let output = result?;
    if writes_database && let Err(error) = rs_tickets::snapshot::write_configured(&store) {
        output::human_stderr(&rs_tickets::i18n::snapshot_warning(cli.lang, &error.to_string()));
    }
    print(&output, verbatim_stdout)
}

/// After a command in a ledger: commits the files its writes touched (05 §3.2, step 3) and starts
/// the background sync (§7.2). Neither can fail the command.
fn commit_and_sync(store: &mut Store, selector: &[OsString], lang: Lang) {
    let Some(root) = store.ledger_root().map(std::path::Path::to_owned) else {
        return;
    };
    let writes = store.take_ledger_writes();
    match git_sync::commit_writes(&root, &writes) {
        git_sync::CommitOutcome::Nothing => {}
        git_sync::CommitOutcome::GitMissing => output::human_stderr(&rs_tickets::i18n::sync_disabled_no_git(lang)),
        git_sync::CommitOutcome::Committed | git_sync::CommitOutcome::Failed(_) => {
            git_sync::spawn_background(&root, selector);
        }
    }
}

/// One line per renumbering on standard error (05 §6.2, step 5).
fn announce_rekeys(rekeyed: &[rs_tickets::store::rekey::Rekeyed]) {
    for rekeyed in rekeyed {
        output::human_stderr(&rekeyed.line());
    }
}

fn print(output: &str, verbatim: bool) -> AppResult<ExitCode> {
    write_stdout(output, verbatim)?;
    Ok(ExitCode::SUCCESS)
}

fn write_stdout(value: &str, verbatim: bool) -> AppResult<()> {
    let value = if verbatim {
        value.to_owned()
    } else {
        output::sanitize_terminal_text(value)
    };
    writeln!(io::stdout().lock(), "{value}").map_err(AppError::from)
}
