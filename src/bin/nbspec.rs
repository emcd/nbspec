//! Notebook-first spec-driven development.

use std::process::ExitCode;

use clap::Parser;
use nbspec::cli::{
    AuthoringVerbArgs, Cli, Command, DisplayView, ServeService, SurveyView,
    ValidateView, failure_report,
};
use nbspec::interchange::{self, ExportOptions, ImportOptions};
use nbspec::mcp::{self, McpConfiguration};
use nbspec::operations::{self, OperationError};

fn main() -> ExitCode {
    normalize_relative_nb_dir();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime")
        .block_on(run())
}

/// Absolutizes a relative explicit `NB_DIR` against the current
/// directory before the runtime starts: baseline store
/// resolution accepted relative explicit stores, while nb-api
/// 0.5.x requires absolute store paths. Executable-only
/// normalization — the shared library constructor stays free of
/// process-global writes for any embedded caller. Empty values
/// keep their unset equivalence and are untouched.
fn normalize_relative_nb_dir() {
    let Some(value) = std::env::var_os("NB_DIR") else {
        return;
    };
    let path = std::path::PathBuf::from(&value);
    if !value.is_empty()
        && path.is_relative()
        && let Ok(absolute) = std::path::absolute(&path)
    {
        // SAFETY: this runs on the process main thread before
        // the Tokio runtime exists, so no other thread can read
        // the environment concurrently.
        unsafe { std::env::set_var("NB_DIR", absolute) };
    }
}

async fn run() -> ExitCode {
    let arguments = Cli::parse();
    match dispatch(arguments).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(DispatchError::ChangeVerb(error)) => {
            // Validation failures print their report verbatim — a
            // summary line followed by `note:line: [artifact]
            // message` diagnostic lines — with NO `Error:` prefix so
            // log scrapers can split on the leading summary. Every
            // other failure carries an `Error:` banner.
            eprintln!("{}", failure_report(&error));
            ExitCode::FAILURE
        },
        Err(DispatchError::Service(error)) => {
            eprintln!("Error: {error:#}");
            ExitCode::FAILURE
        },
    }
}

/// Top-level dispatch errors. The two arms map to two distinct
/// terminal-failure presentations: change-verb errors go through
/// [`failure_report`] (which strips the `Error:` banner for
/// validation failures), service errors go through anyhow's banner.
enum DispatchError {
    ChangeVerb(OperationError),
    Service(anyhow::Error),
}

async fn dispatch(arguments: Cli) -> Result<(), DispatchError> {
    match &arguments.command {
        Command::Serve { service } => {
            run_service(service, arguments.notebook.as_deref())
                .await
                .map_err(DispatchError::Service)
        },
        verb => run_change_verb(&arguments, verb).await,
    }
}

async fn run_service(
    service: &ServeService,
    notebook: Option<&str>,
) -> anyhow::Result<()> {
    match service {
        ServeService::Mcp => {
            let configuration = McpConfiguration {
                notebook: notebook.map(String::from),
            };
            mcp::run(configuration).await
        },
    }
}

/// Resolves the review comment from its CLI source: `--comment` is
/// literal content on every surface, while `--comment-file` reads the
/// named file, or standard input when the path is `-`. Mutual
/// exclusion of the two options is enforced by the clap grammar;
/// operations receives resolved text either way. CLI-only affordance:
/// the MCP tool takes only the literal comment string.
fn resolve_comment(
    comment: Option<&str>,
    comment_file: Option<&str>,
) -> Result<Option<String>, DispatchError> {
    let Some(path) = comment_file else {
        return Ok(comment.map(String::from));
    };
    let content = if path == "-" {
        let mut buffer = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut buffer)
            .map(|_| buffer)
            .map_err(|error| {
                anyhow::Error::new(error).context(
                    "cannot read the review comment from standard input",
                )
            })
    } else {
        std::fs::read_to_string(path).map_err(|error| {
            anyhow::Error::new(error)
                .context(format!("cannot read the review comment file {path}"))
        })
    }
    .map_err(DispatchError::Service)?;
    Ok(Some(content))
}

/// Resolves an authoring body from its CLI source: `--body` is
/// literal content, `--body-file` reads the named file (or
/// standard input for `-`). Mutual exclusion is enforced by the
/// clap grammar; the MCP tools take only the literal string.
fn resolve_body(
    args: &AuthoringVerbArgs,
) -> Result<Option<String>, DispatchError> {
    let Some(path) = args.body_file.as_deref() else {
        return Ok(args.body.clone());
    };
    let content = if path == "-" {
        let mut buffer = String::new();
        match std::io::Read::read_to_string(&mut std::io::stdin(), &mut buffer)
        {
            Ok(_) => buffer,
            Err(error) => {
                return Err(DispatchError::Service(
                    anyhow::Error::new(error).context(
                        "cannot read the authoring body from standard input",
                    ),
                ));
            },
        }
    } else {
        match std::fs::read_to_string(path) {
            Ok(content) => content,
            Err(error) => {
                return Err(DispatchError::Service(
                    anyhow::Error::new(error).context(format!(
                        "cannot read the authoring body file {path}"
                    )),
                ));
            },
        }
    };
    Ok(Some(content))
}

async fn run_change_verb(
    arguments: &Cli,
    command: &Command,
) -> Result<(), DispatchError> {
    let config =
        operations::context::pinned_nb_config(arguments.notebook.clone());
    let client = nb_api::NbClient::new(&config).map_err(|e| {
        DispatchError::Service(anyhow::Error::msg(e.to_string()))
    })?;
    let notebook = arguments.notebook.as_deref();
    let output = match command {
        Command::Create { proposal_id, title } => {
            operations::create(
                &client,
                notebook,
                proposal_id,
                title.as_deref(),
            )
            .await
        },
        Command::Add { args } => {
            let body = resolve_body(args)?;
            operations::author(
                &client,
                notebook,
                &args.proposal_id,
                operations::AuthoringVerb::Add,
                &args.document,
                &args.unit,
                body.as_deref(),
                args.to.as_deref(),
            )
            .await
        },
        Command::Modify { args } => {
            let body = resolve_body(args)?;
            operations::author(
                &client,
                notebook,
                &args.proposal_id,
                operations::AuthoringVerb::Modify,
                &args.document,
                &args.unit,
                body.as_deref(),
                args.to.as_deref(),
            )
            .await
        },
        Command::Remove { args } => {
            let body = resolve_body(args)?;
            operations::author(
                &client,
                notebook,
                &args.proposal_id,
                operations::AuthoringVerb::Remove,
                &args.document,
                &args.unit,
                body.as_deref(),
                args.to.as_deref(),
            )
            .await
        },
        Command::Rename { args } => {
            let body = resolve_body(args)?;
            operations::author(
                &client,
                notebook,
                &args.proposal_id,
                operations::AuthoringVerb::Rename,
                &args.document,
                &args.unit,
                body.as_deref(),
                args.to.as_deref(),
            )
            .await
        },
        Command::Edit { args } => {
            let body = resolve_body(args)?;
            operations::author(
                &client,
                notebook,
                &args.proposal_id,
                operations::AuthoringVerb::Edit,
                &args.document,
                &args.unit,
                body.as_deref(),
                args.to.as_deref(),
            )
            .await
        },
        Command::Display { view } => match view {
            DisplayView::Status {
                include_contents,
                proposal_id,
            } => {
                operations::display_status(
                    &client,
                    notebook,
                    proposal_id,
                    *include_contents,
                )
                .await
            },
            DisplayView::Instructions {
                proposal_id,
                proposal_part_class_id,
            } => {
                operations::display_instructions(
                    &client,
                    notebook,
                    proposal_id,
                    proposal_part_class_id,
                )
                .await
            },
            DisplayView::Differences {
                document,
                unit,
                names_only,
                proposal_id,
            } => {
                operations::display_differences(
                    &client,
                    notebook,
                    proposal_id,
                    document.as_deref(),
                    unit.as_deref(),
                    *names_only,
                )
                .await
            },
        },
        Command::Survey { view } => {
            let view = match view {
                Some(SurveyView::Archives) => {
                    operations::survey::SurveyView::Archives
                },
                _ => operations::survey::SurveyView::Overview,
            };
            operations::survey(&client, notebook, view).await
        },
        Command::Render { proposal_id, diff } => {
            operations::render(&client, notebook, proposal_id, *diff).await
        },
        Command::Merge {
            proposal_id,
            force,
            strict,
        } => {
            operations::merge(&client, notebook, proposal_id, *force, *strict)
                .await
        },
        Command::Validate { view } => match view {
            Some(ValidateView::Proposal { proposal_id }) => {
                operations::validate(&client, notebook, proposal_id).await
            },
            Some(ValidateView::Proposals) => {
                operations::validate_proposals(&client, notebook).await
            },
            Some(ValidateView::Artifacts) => {
                operations::validate_artifacts(&client, notebook).await
            },
            None => operations::validate_all(&client, notebook).await,
        },
        Command::Review {
            proposal_id,
            gate,
            verdict,
            comment,
            comment_file,
            reviewer,
        } => {
            let comment =
                resolve_comment(comment.as_deref(), comment_file.as_deref())?;
            operations::review(
                &client,
                notebook,
                proposal_id,
                gate,
                (*verdict).into(),
                reviewer.as_deref(),
                comment.as_deref(),
            )
            .await
        },
        Command::Import {
            root,
            dry_run,
            delete_original,
            no_active,
            no_archives,
        } => {
            interchange::import(
                &client,
                notebook,
                root,
                ImportOptions {
                    dry_run: *dry_run,
                    delete_original: *delete_original,
                    no_active: *no_active,
                    no_archives: *no_archives,
                },
            )
            .await
        },
        Command::Export {
            proposal_id,
            target,
            dry_run,
            overwrite,
        } => {
            interchange::export(
                &client,
                notebook,
                proposal_id,
                target,
                ExportOptions {
                    dry_run: *dry_run,
                    overwrite: *overwrite,
                },
            )
            .await
        },
        Command::Serve { .. } => {
            unreachable!("serve dispatched in dispatch()")
        },
    };
    match output {
        Ok(outcome) => {
            println!("{}", outcome.text);
            Ok(())
        },
        Err(error) => Err(DispatchError::ChangeVerb(error)),
    }
}
