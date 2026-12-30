//! The lead's commands as MCP tools, for a Codex session that leads. Codex starts
//! this program itself, outside the session's sandbox, and ends it with the session.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, RequestMetaObject};
use rmcp::{ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use crate::flow::{Caller, Flow};
use crate::ticket::{Choice, Client};

struct Tools;

#[derive(Deserialize, JsonSchema)]
struct Repo {
    /// Absolute path of the repository you work in
    folder: PathBuf,
}

#[derive(Deserialize, JsonSchema)]
struct One {
    /// Absolute path of the repository you work in
    folder: PathBuf,
    /// Ticket id, such as T-012
    ticket: String,
}

#[derive(Deserialize, JsonSchema)]
struct Maybe {
    /// Absolute path of the repository you work in
    folder: PathBuf,
    /// Ticket id; leave out for all tickets
    ticket: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct New {
    /// Absolute path of the repository you work in
    folder: PathBuf,
    title: String,
    /// The app whose session does the work
    to: Client,
}

#[derive(Deserialize, JsonSchema)]
struct Dispatch {
    /// Absolute path of the repository you work in
    folder: PathBuf,
    /// Ticket id, such as T-012
    ticket: String,
    #[serde(flatten)]
    choice: Choice,
    /// Fill in a new chat for the user to send; only when the automatic route is broken
    #[serde(default)]
    by_hand: bool,
}

#[derive(Deserialize, JsonSchema)]
struct Accept {
    /// Absolute path of the repository you work in
    folder: PathBuf,
    /// Ticket id, such as T-012
    ticket: String,
    /// You read the change to a file of known violations and it is intended
    #[serde(default)]
    allow_baseline: bool,
}

#[derive(Deserialize, JsonSchema)]
struct Reject {
    /// Absolute path of the repository you work in
    folder: PathBuf,
    /// Ticket id, such as T-012
    ticket: String,
    /// What is wrong and what has to change
    text: String,
    #[serde(flatten)]
    choice: Choice,
    /// The user agreed to more than two rejections
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize, JsonSchema)]
struct Answer {
    /// Absolute path of the repository you work in
    folder: PathBuf,
    /// Ticket id, such as T-012
    ticket: String,
    /// The answer for the session
    text: String,
    #[serde(flatten)]
    choice: Choice,
}

#[derive(Deserialize, JsonSchema)]
struct Clean {
    /// Absolute path of the repository you work in
    folder: PathBuf,
    /// Ticket id, such as T-012
    ticket: String,
    /// Also delete uncommitted or unmerged work
    #[serde(default)]
    force: bool,
}

/// Which session is calling. Nothing runs without it: a worker could otherwise
/// dispatch or judge, and results would have nowhere to go.
fn caller(meta: &RequestMetaObject) -> Result<Caller> {
    let turn = match meta.0.get("x-codex-turn-metadata") {
        Some(Value::String(text)) => serde_json::from_str(text)?,
        Some(turn) => turn.clone(),
        None => Value::Null,
    };
    if let Some(id) = turn["thread_id"].as_str() {
        return Ok(Caller {
            client: Some(Client::Codex),
            session: Some(id.into()),
        });
    }
    let from_env = crate::caller();
    if from_env.session.is_none() {
        bail!(
            "the app did not say which session is calling; run the `arcgentic` command line instead"
        );
    }
    Ok(from_env)
}

async fn run(
    meta: RequestMetaObject,
    folder: PathBuf,
    act: impl FnOnce(&Flow) -> Result<String> + Send + 'static,
) -> CallToolResult {
    // Gates can take minutes, and the server has to keep answering meanwhile.
    let done =
        tokio::task::spawn_blocking(move || act(&crate::open_flow(&folder, caller(&meta)?)?)).await;
    match done.map_err(anyhow::Error::from).flatten() {
        Ok(said) => CallToolResult::success(vec![ContentBlock::text(said)]),
        Err(e) => CallToolResult::error(vec![ContentBlock::text(format!("{e:#}"))]),
    }
}

#[tool_router]
impl Tools {
    #[tool(
        description = "Where every ticket stands, or everything about one",
        annotations(read_only_hint = true)
    )]
    async fn status(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<Maybe>,
    ) -> CallToolResult {
        run(meta, p.folder, move |f| match &p.ticket {
            Some(id) => f.details(id),
            None => f.overview(),
        })
        .await
    }

    #[tool(
        description = "List the gates, baselines, Git hooks and CI files this project already has",
        annotations(read_only_hint = true)
    )]
    async fn surface(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<Repo>,
    ) -> CallToolResult {
        run(meta, p.folder, |f| crate::surface::report(&f.top)).await
    }

    #[tool(
        description = "Reasons for rejecting work that came up in more than one ticket",
        annotations(read_only_hint = true)
    )]
    async fn lesson(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<Repo>,
    ) -> CallToolResult {
        run(meta, p.folder, Flow::lesson).await
    }

    #[tool(
        description = "The models a ticket to either app can name",
        annotations(read_only_hint = true)
    )]
    async fn models(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<Repo>,
    ) -> CallToolResult {
        run(meta, p.folder, |f| Ok(f.models())).await
    }

    #[tool(description = "Create a ticket file to fill in; returns its path")]
    async fn new_ticket(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<New>,
    ) -> CallToolResult {
        run(meta, p.folder, move |f| {
            Ok(f.new_ticket(&p.title, p.to)?.display().to_string())
        })
        .await
    }

    #[tool(
        description = "List everything that stops a ticket from being sent",
        annotations(read_only_hint = true)
    )]
    async fn check_ticket(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<One>,
    ) -> CallToolResult {
        run(meta, p.folder, move |f| f.check_report(&p.ticket)).await
    }

    #[tool(
        description = "Send a ticket to a visible desktop session in its own worktree. You get a \
                       message when it finishes: end your turn, do not wait or poll"
    )]
    async fn dispatch(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<Dispatch>,
    ) -> CallToolResult {
        run(meta, p.folder, move |f| {
            f.dispatch(&p.ticket, &p.choice, p.by_hand)
        })
        .await
    }

    #[tool(description = "Commit a finished ticket's work and run its gates on that commit")]
    async fn collect(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<One>,
    ) -> CallToolResult {
        run(meta, p.folder, move |f| f.collect(&p.ticket)).await
    }

    #[tool(description = "Approve a delivered commit after you read its diff, or close a review")]
    async fn accept(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<Accept>,
    ) -> CallToolResult {
        run(meta, p.folder, move |f| {
            f.accept(&p.ticket, p.allow_baseline)
        })
        .await
    }

    #[tool(description = "Send a delivery back to the same session with what has to change")]
    async fn reject(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<Reject>,
    ) -> CallToolResult {
        run(meta, p.folder, move |f| {
            f.reject(&p.ticket, &p.text, &p.choice, p.force)
        })
        .await
    }

    #[tool(description = "Answer a blocked ticket")]
    async fn send(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<Answer>,
    ) -> CallToolResult {
        run(meta, p.folder, move |f| {
            f.send(&p.ticket, &p.text, &p.choice)
        })
        .await
    }

    #[tool(description = "The ticket file changed: send the new version to its session")]
    async fn revise(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<One>,
    ) -> CallToolResult {
        run(meta, p.folder, move |f| f.revise(&p.ticket)).await
    }

    #[tool(description = "Stop following a ticket")]
    async fn cancel(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<One>,
    ) -> CallToolResult {
        run(meta, p.folder, move |f| f.cancel(&p.ticket)).await
    }

    #[tool(
        description = "In which order to merge the accepted tickets",
        annotations(read_only_hint = true)
    )]
    async fn merge_plan(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<Repo>,
    ) -> CallToolResult {
        run(meta, p.folder, Flow::merge_plan).await
    }

    #[tool(description = "Put an accepted ticket on its base branch; never pushes")]
    async fn merge(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<One>,
    ) -> CallToolResult {
        run(meta, p.folder, move |f| f.merge(&p.ticket)).await
    }

    #[tool(description = "Remove the worktree and branch of a ticket that is over")]
    async fn clean(
        &self,
        meta: RequestMetaObject,
        Parameters(p): Parameters<Clean>,
    ) -> CallToolResult {
        run(meta, p.folder, move |f| f.clean(&p.ticket, p.force)).await
    }
}

#[tool_handler(
    name = "arcgentic",
    instructions = "Split work into tickets and hand them to visible desktop sessions. A ticket is \
                    a file; new_ticket creates one, dispatch sends it, collect commits and tests \
                    the result, then you read the diff and accept or reject it, and merge."
)]
impl ServerHandler for Tools {}

pub fn serve() -> Result<()> {
    tokio::runtime::Runtime::new()?.block_on(async {
        Tools
            .serve(rmcp::transport::stdio())
            .await?
            .waiting()
            .await?;
        Ok(())
    })
}

/// Add this server to a Codex config file, keeping everything that is in it.
pub fn install(file: &Path) -> Result<String> {
    let exe = std::env::current_exe()?;
    let exe = exe.to_str().context("the program's path is not text")?;
    let mut entry = toml::toml! {
        args = ["mcp", "serve"]
        tool_timeout_sec = 3600
    };
    entry.insert("command".into(), exe.into());
    let entry = toml::Value::Table(entry);

    let old = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("read {}", file.display())),
    };
    let find = |text: &str| -> Result<Option<toml::Value>> {
        let table: toml::Table =
            toml::from_str(text).with_context(|| format!("{} is not valid", file.display()))?;
        Ok(table
            .get("mcp_servers")
            .and_then(|s| s.get("arcgentic"))
            .cloned())
    };
    match find(&old)? {
        Some(e) if e == entry => {
            return Ok(format!("Already set up in {}.", file.display()));
        }
        Some(_) => bail!(
            "{} already has another [mcp_servers.arcgentic]; remove that section first",
            file.display()
        ),
        None => {}
    }
    let gap = if old.is_empty() { "" } else { "\n" };
    let new = format!(
        "{}{gap}[mcp_servers.arcgentic]\n{}",
        old,
        toml::to_string(&entry)?
    );
    // Fails when `mcp_servers` is written in a way that cannot be added to at the end.
    find(&new).context("add the section by hand")?;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(file, new).with_context(|| format!("write {}", file.display()))?;
    Ok(format!(
        "Added to {}. New Codex sessions there have the arcgentic tools. It holds a path on this \
         Mac, so do not commit it.",
        file.display()
    ))
}
