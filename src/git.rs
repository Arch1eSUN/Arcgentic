//! Thin wrapper over the git command line.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result, bail};

pub fn command(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.current_dir(dir).env("GIT_TERMINAL_PROMPT", "0");
    // Set while a git hook runs; they would point every call at the wrong repository.
    for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"] {
        c.env_remove(var);
    }
    c
}

pub fn output(dir: &Path, args: &[&str]) -> Result<Output> {
    command(dir)
        .args(args)
        .output()
        .with_context(|| format!("run git in {}", dir.display()))
}

/// Standard output without the trailing newline; an error carries what git said.
pub fn run(dir: &Path, args: &[&str]) -> Result<String> {
    let out = output(dir, args)?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        let said = if said.trim().is_empty() {
            String::from_utf8_lossy(&out.stdout)
        } else {
            said
        };
        bail!("git {}: {}", args.join(" "), said.trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

pub fn ok(dir: &Path, args: &[&str]) -> bool {
    output(dir, args).is_ok_and(|o| o.status.success())
}

/// Output of a `-z` command, one entry per file.
pub fn files(dir: &Path, args: &[&str]) -> Result<Vec<String>> {
    let text = run(dir, args)?;
    Ok(text
        .split('\0')
        .filter(|f| !f.is_empty())
        .map(str::to_string)
        .collect())
}

pub fn toplevel(dir: &Path) -> Result<PathBuf> {
    let top = run(dir, &["rev-parse", "--show-toplevel"])?;
    Ok(PathBuf::from(top).canonicalize()?)
}

/// The repository's main folder, also when `dir` is one of its linked worktrees.
pub fn main_worktree(dir: &Path) -> Result<PathBuf> {
    let list = run(dir, &["worktree", "list", "--porcelain"])?;
    let first = list
        .lines()
        .next()
        .and_then(|l| l.strip_prefix("worktree "))
        .context("git listed no worktree")?;
    Ok(PathBuf::from(first).canonicalize()?)
}

/// Where `branch` is checked out, if anywhere.
pub fn checked_out_at(dir: &Path, branch: &str) -> Result<Option<PathBuf>> {
    let list = run(dir, &["worktree", "list", "--porcelain"])?;
    let want = format!("branch refs/heads/{branch}");
    let mut folder = None;
    for line in list.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            folder = Some(PathBuf::from(path));
        } else if line == want {
            return Ok(folder);
        }
    }
    Ok(None)
}

pub fn commit_of(dir: &Path, rev: &str) -> Result<String> {
    run(
        dir,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{rev}^{{commit}}"),
        ],
    )
    .with_context(|| format!("`{rev}` is not a commit here"))
}

/// Uncommitted changes, untracked files included, ignored files not.
pub fn dirty(dir: &Path) -> Result<Vec<String>> {
    Ok(
        run(dir, &["status", "--porcelain", "--untracked-files=all"])?
            .lines()
            .map(str::to_string)
            .collect(),
    )
}
