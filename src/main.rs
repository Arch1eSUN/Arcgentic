//! arcgentic: one lead session splits the work into tickets; visible sessions in
//! the desktop apps do them; this program carries, commits, tests and merges.

mod claude;
mod codex;
mod config;
mod doctor;
mod flow;
mod gate;
mod git;
mod globs;
mod lesson;
mod lock;
mod mcp;
mod migrate;
mod names;
mod order;
mod refs;
mod round;
mod store;
mod surface;
mod ticket;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};

use crate::flow::{Caller, Flow};
use crate::store::Store;
use crate::ticket::{Choice, Client};

#[derive(Parser)]
#[command(name = "arcgentic", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Ticket files
    #[command(subcommand)]
    Ticket(TicketCmd),
    /// Send a ticket to a visible session in its own worktree
    Dispatch {
        id: String,
        #[command(flatten)]
        choice: Choice,
        /// Fill in a new chat for the user to send, when the automatic route is broken
        #[arg(long)]
        by_hand: bool,
    },
    /// Wait until one of these tickets needs you. Exit code: 0 finished, 3 blocked, 4 timed out
    Wait {
        #[arg(required = true)]
        ids: Vec<String>,
        #[arg(long, value_name = "SECONDS")]
        timeout: Option<u64>,
    },
    /// Where every ticket stands, or everything about one
    Status { id: Option<String> },
    /// Commit a finished ticket's work and run its gates on that commit
    Collect { id: String },
    /// Approve a delivered commit, or close a review
    Accept {
        id: String,
        /// The change to a file of known violations was read and is intended
        #[arg(long)]
        allow_baseline: bool,
    },
    /// Send a delivery back to the same session
    Reject {
        id: String,
        #[command(flatten)]
        text: Text,
        #[command(flatten)]
        choice: Choice,
        /// The user agreed to more than two rejections
        #[arg(long)]
        force: bool,
    },
    /// Answer a blocked ticket
    Send {
        id: String,
        #[command(flatten)]
        text: Text,
        #[command(flatten)]
        choice: Choice,
    },
    /// The ticket file changed: send the new version to its session
    Revise { id: String },
    /// Stop following a ticket
    Cancel { id: String },
    /// Show accepted tickets in merge order and warn about lower reservations
    MergePlan,
    /// Put an accepted ticket on its base branch
    Merge { id: String },
    /// Remove the worktree and branch of a ticket that is over
    Clean {
        id: String,
        /// Also delete uncommitted or unmerged work
        #[arg(long)]
        force: bool,
    },
    /// The models a ticket to either app can name
    Models,
    /// List configured gates, baselines, active Git hooks and CI files
    Surface,
    /// Run one configured gate here, taking its lock
    Gate { name: String },
    /// Run a command while holding a machine-wide lock
    Lock {
        name: String,
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// Codex projects
    #[command(subcommand)]
    Project(ProjectCmd),
    /// The same commands as tools, for a Codex session that leads
    #[command(subcommand)]
    Mcp(McpCmd),
    /// Reasons for rejecting work that came up in more than one ticket
    Lesson,
    /// Index of the reference repositories this project studies
    #[command(subcommand)]
    TrackRefs(refs::RefsCmd),
    /// Turn an unfinished arcgentic 2.x round into a ticket draft
    Migrate {
        /// The app that does the work, when the 2.x state does not say
        #[arg(long)]
        to: Option<Client>,
    },
    /// In a Claude session: wait to be handed a ticket, then print it
    Next {
        #[arg(long)]
        ticket: Option<String>,
    },
    /// In the Claude session that got a ticket: which name and model it should have
    Begin { id: String },
    /// Check that the routes into both apps still work
    Doctor {
        /// Send one tiny Codex turn through the whole route
        #[arg(long)]
        live: bool,
        #[arg(long, requires = "live", default_value = "gpt-6.3-astra")]
        model: String,
        #[arg(long, requires = "live", default_value = "low")]
        effort: String,
    },
    /// What 2.x called `mcp serve`; existing client setups still use it
    #[command(hide = true)]
    McpServe,
    #[command(hide = true)]
    Notify { id: String, reference: String },
}

#[derive(Subcommand)]
enum TicketCmd {
    /// Write a ticket file to fill in
    New {
        title: String,
        #[arg(long)]
        to: Client,
    },
    /// List everything that stops a ticket from being sent
    Check { id: String },
}

#[derive(Subcommand)]
enum McpCmd {
    /// Give Codex sessions in this project the arcgentic tools
    Install {
        /// In every project, through your own Codex config
        #[arg(long)]
        global: bool,
    },
    /// Codex starts this itself
    Serve,
}

#[derive(Subcommand)]
enum ProjectCmd {
    /// Show the project this repository belongs to
    Show,
    /// Add this repository as a Codex project
    Add {
        /// Defaults to the folder name
        #[arg(long)]
        name: Option<String>,
    },
}

#[derive(Args)]
#[group(required = true, multiple = false)]
struct Text {
    // A reason often starts with a list item.
    #[arg(long, allow_hyphen_values = true)]
    text: Option<String>,
    #[arg(long, value_name = "PATH")]
    file: Option<PathBuf>,
}

impl Text {
    fn read(self) -> Result<String> {
        match (self.text, self.file) {
            (Some(t), _) => Ok(t),
            (None, Some(f)) => {
                std::fs::read_to_string(&f).with_context(|| format!("read {}", f.display()))
            }
            (None, None) => Ok(String::new()),
        }
    }
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn caller() -> Caller {
    let session = |name| std::env::var(name).ok().filter(|s| !s.is_empty());
    if let Some(s) = session("CLAUDE_CODE_SESSION_ID") {
        return Caller {
            client: Some(Client::Claude),
            session: Some(s),
        };
    }
    match session("CODEX_THREAD_ID") {
        Some(s) => Caller {
            client: Some(Client::Codex),
            session: Some(s),
        },
        None => Caller::default(),
    }
}

fn data_dir() -> Result<PathBuf> {
    if let Some(home) = env_path("ARCGENTIC_HOME") {
        return Ok(home);
    }
    Ok(home_dir()?.join("Library/Application Support/Arcgentic"))
}

fn home_dir() -> Result<PathBuf> {
    env_path("HOME").context("HOME is not set")
}

fn open_flow(dir: &Path, caller: Caller) -> Result<Flow> {
    let home = home_dir()?;
    let data = data_dir()?;
    let opener = env_path("ARCGENTIC_OPEN").unwrap_or_else(|| "/usr/bin/open".into());
    let bundled = PathBuf::from(codex::APP).join("Contents/Resources/codex-cli/bin/codex");
    let top = git::toplevel(dir).context("run this inside a git repository")?;
    Ok(Flow {
        names: names::Names::load(&data)?,
        worktrees: match env_path("ARCGENTIC_HOME") {
            Some(h) => h.join("worktrees"),
            None => home.join(".arcgentic/worktrees"),
        },
        store: Store::open(&data.join("arcgentic.db"))?,
        data,
        codex: codex::Codex {
            bin: env_path("ARCGENTIC_CODEX_BIN").unwrap_or(bundled),
            home: env_path("CODEX_HOME").unwrap_or_else(|| home.join(".codex")),
            opener: opener.clone(),
            osascript: env_path("ARCGENTIC_OSASCRIPT")
                .unwrap_or_else(|| "/usr/bin/osascript".into()),
        },
        claude: claude::Claude {
            home: env_path("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude")),
            app: env_path("ARCGENTIC_CLAUDE_APP").unwrap_or_else(|| {
                home.join("Library/Application Support/Claude/claude-code-sessions")
            }),
            opener,
        },
        caller,
        root: git::main_worktree(&top)?,
        top,
    })
}

/// "1 ticket", "2 tickets"
fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn parse_args() -> Cli {
    Cli::try_parse().unwrap_or_else(|e| {
        let command = std::env::args().nth(1).unwrap_or_default();
        if e.kind() == clap::error::ErrorKind::InvalidSubcommand
            && let Some(instead) = migrate::instead(&command)
        {
            eprintln!("arcgentic: `{command}` was part of 2.x; {instead}");
            std::process::exit(2);
        }
        e.exit()
    })
}

fn main() -> ExitCode {
    match run(parse_args().command) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("arcgentic: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Cmd) -> Result<ExitCode> {
    // These need no repository.
    if let Cmd::Lock { name, command } = command {
        return with_lock(&name, &command);
    }
    if let Cmd::Mcp(McpCmd::Serve) | Cmd::McpServe = command {
        mcp::serve()?;
        return Ok(ExitCode::SUCCESS);
    }
    if let Cmd::TrackRefs(command) = command {
        println!("{}", refs::run(command)?);
        return Ok(ExitCode::SUCCESS);
    }
    let dir = std::env::current_dir()?;
    if let Cmd::Surface = command {
        println!("{}", surface::report(&git::toplevel(&dir)?)?);
        return Ok(ExitCode::SUCCESS);
    }
    let flow = open_flow(&dir, caller())?;
    let said = match command {
        Cmd::Ticket(TicketCmd::New { title, to }) => {
            flow.new_ticket(&title, to)?.display().to_string()
        }
        Cmd::Ticket(TicketCmd::Check { id }) => flow.check_report(&id)?,
        Cmd::Mcp(McpCmd::Install { global }) => {
            let folder = if global {
                flow.codex.home.clone()
            } else {
                // Lead sessions open in the project's folder, so that is where Codex looks.
                flow.codex.project_for(&flow.root)?.root.join(".codex")
            };
            mcp::install(&folder.join("config.toml"))?
        }
        Cmd::Dispatch {
            id,
            choice,
            by_hand,
        } => flow.dispatch(&id, &choice, by_hand)?,
        Cmd::Wait { ids, timeout } => {
            let Some(live) = flow.wait(&ids, timeout.map(Duration::from_secs))? else {
                println!("Still working: {}", ids.join(", "));
                return Ok(ExitCode::from(4));
            };
            println!("{}", flow.next_step(&live));
            return Ok(ExitCode::from(if live.blocked_reason().is_some() {
                3
            } else {
                0
            }));
        }
        Cmd::Status { id: None } => flow.overview()?,
        Cmd::Status { id: Some(id) } => flow.details(&id)?,
        Cmd::Collect { id } => flow.collect(&id)?,
        Cmd::Accept { id, allow_baseline } => flow.accept(&id, allow_baseline)?,
        Cmd::Reject {
            id,
            text,
            choice,
            force,
        } => flow.reject(&id, &text.read()?, &choice, force)?,
        Cmd::Send { id, text, choice } => flow.send(&id, &text.read()?, &choice)?,
        Cmd::Revise { id } => flow.revise(&id)?,
        Cmd::Cancel { id } => flow.cancel(&id)?,
        Cmd::MergePlan => flow.merge_plan()?,
        Cmd::Merge { id } => flow.merge(&id)?,
        Cmd::Clean { id, force } => flow.clean(&id, force)?,
        Cmd::Gate { name } => return run_gate(&flow, &name),
        Cmd::Project(ProjectCmd::Show) => {
            let p = flow.codex.project_for(&flow.root)?;
            format!("Codex project \"{}\" at {}", p.name, p.root.display())
        }
        Cmd::Project(ProjectCmd::Add { name }) => {
            if let Ok(p) = flow.codex.project_for(&flow.root) {
                bail!(
                    "this repository already belongs to \"{}\" at {}",
                    p.name,
                    p.root.display()
                );
            }
            let folder = flow.root.file_name().unwrap_or_default().to_string_lossy();
            let name = name.unwrap_or_else(|| folder.into_owned());
            let p = flow.codex.create_project(&name, &flow.root)?;
            format!(
                "Added Codex project \"{}\" at {}.",
                p.name,
                p.root.display()
            )
        }
        Cmd::Models => flow.models(),
        Cmd::Lesson => flow.lesson()?,
        Cmd::Migrate { to } => migrate::run(&flow, to)?,
        Cmd::Next { ticket } => flow.next(ticket.as_deref())?,
        Cmd::Begin { id } => flow.begin(&id)?,
        Cmd::Notify { id, reference } => {
            flow.notify(&id, &reference)?;
            return Ok(ExitCode::SUCCESS);
        }
        Cmd::Doctor {
            live,
            model,
            effort,
        } => {
            if live {
                println!("{}", doctor::live(&flow, &model, &effort)?);
                return Ok(ExitCode::SUCCESS);
            }
            let findings = doctor::check(&flow);
            for f in &findings {
                println!("{} {}", f.mark, f.text);
            }
            return Ok(ExitCode::from(u8::from(
                findings.iter().any(doctor::Finding::failed),
            )));
        }
        Cmd::Surface
        | Cmd::Lock { .. }
        | Cmd::TrackRefs(_)
        | Cmd::McpServe
        | Cmd::Mcp(McpCmd::Serve) => unreachable!("handled above"),
    };
    println!("{said}");
    Ok(ExitCode::SUCCESS)
}

fn with_lock(name: &str, command: &[String]) -> Result<ExitCode> {
    let _lock = lock::acquire(&data_dir()?.join("locks"), name, |who| {
        eprintln!("waiting for lock `{name}`, held by {who}");
    })?;
    let status = Command::new(&command[0])
        .args(&command[1..])
        .status()
        .with_context(|| format!("start {}", command[0]))?;
    Ok(exit_code(status.code().unwrap_or(-1)))
}

fn run_gate(flow: &Flow, name: &str) -> Result<ExitCode> {
    let config = config::Config::in_folder(&flow.top)?;
    let gate = config
        .gates
        .get(name)
        .with_context(|| format!("no gate `{name}` in {}", config::FILE))?;
    let log = flow.data.join("logs/by-hand").join(format!("{name}.log"));
    let run = gate::run(name, gate, &flow.top, &log, &flow.locks())?;
    println!(
        "{}",
        gate::tail(&log, if run.exit_code == 0 { 5 } else { 60 })
    );
    println!("{}", gate::line(&run, false));
    Ok(exit_code(run.exit_code))
}

/// Exit codes are one byte; anything that does not fit still has to read as failure.
fn exit_code(code: i32) -> ExitCode {
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
