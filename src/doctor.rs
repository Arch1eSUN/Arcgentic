//! Is everything the routes rely on still there? App updates can break them.

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::codex::{self, NEEDED};
use crate::flow::{Flow, app_is_running};

pub struct Finding {
    pub mark: &'static str,
    pub text: String,
}

const FAIL: &str = "FAIL";

impl Finding {
    pub fn failed(&self) -> bool {
        self.mark == FAIL
    }
}

fn finding(what: &str, result: Result<String>) -> Finding {
    match result {
        Ok(detail) => Finding {
            mark: "ok  ",
            text: format!("{what}: {detail}"),
        },
        Err(e) => Finding {
            mark: FAIL,
            text: format!("{what}: {e:#}"),
        },
    }
}

fn app_version(app: &str) -> Result<String> {
    let out = Command::new("/usr/bin/defaults")
        .args([
            "read",
            &format!("{app}/Contents/Info"),
            "CFBundleShortVersionString",
        ])
        .output()?;
    if !out.status.success() {
        bail!("{app} is not installed");
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Ask the installed app to describe its interface and compare it with what we use.
fn interface(flow: &Flow) -> Result<String> {
    let dir = flow.data.join("schema");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let out = Command::new(&flow.codex.bin)
        .args([
            "app-server",
            "generate-json-schema",
            "--experimental",
            "--out",
        ])
        .arg(&dir)
        .output()
        .with_context(|| format!("run {}", flow.codex.bin.display()))?;
    if !out.status.success() {
        bail!(
            "could not export it: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let requests = std::fs::read_to_string(dir.join("ClientRequest.json"))?;
    let mut missing = Vec::new();
    for (method, params, fields) in NEEDED {
        if !requests.contains(&format!("\"{method}\"")) {
            missing.push(method.to_string());
            continue;
        }
        let file = dir.join("v2").join(format!("{params}.json"));
        let schema: Value = serde_json::from_str(&std::fs::read_to_string(&file)?)?;
        for field in fields {
            if schema["properties"].get(field).is_none() {
                missing.push(format!("{method}.{field}"));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    if !missing.is_empty() {
        bail!("this version no longer has {}", missing.join(", "));
    }
    Ok(format!("all {} methods are there", NEEDED.len()))
}

fn project(flow: &Flow) -> Finding {
    let found = flow.codex.project_for(&flow.root);
    let link = found
        .as_ref()
        .is_ok_and(|p| p.root.ancestors().any(Path::is_symlink));
    let text = found.map(|p| format!("\"{}\" at {}", p.name, p.root.display()));
    let mut finding = finding("Codex project", text);
    if link {
        finding.mark = "note";
        let _ = write!(
            finding.text,
            ", which is a link. The Codex sandbox cannot write through it, so in a session that \
             leads from there every command waits for approval first. Adding {} as a project in \
             the app avoids that",
            flow.root.display()
        );
    }
    finding
}

pub fn check(flow: &Flow) -> Vec<Finding> {
    let version = app_version(codex::APP);
    let last = flow.store.meta("live_check").ok().flatten();
    let live = match (&version, last) {
        (Ok(now), Some(then)) if *now == then => Ok(format!("last passed on this version, {now}")),
        (Ok(now), Some(then)) => Err(anyhow::anyhow!(
            "last passed on {then}, now {now}; run `arcgentic doctor --live` (one small Codex turn)"
        )),
        _ => Err(anyhow::anyhow!(
            "never run here; run `arcgentic doctor --live` (one small Codex turn)"
        )),
    };
    vec![
        finding("ChatGPT app", version),
        finding(
            "ChatGPT running",
            Ok(if app_is_running("ChatGPT") {
                "yes".into()
            } else {
                "no; the first dispatch opens it".into()
            }),
        ),
        finding("Codex interface", interface(flow)),
        project(flow),
        finding("Claude app", app_version("/Applications/Claude.app")),
        finding("whole route", live),
    ]
}

/// Send one tiny read-only ticket through the whole Codex route.
pub fn live(flow: &Flow, model: &str, effort: &str) -> Result<String> {
    let version = app_version(codex::APP)?;
    let said = flow.trial(model, effort)?;
    flow.store.set_meta("live_check", &version)?;
    Ok(format!(
        "{said}\nThe whole route works on ChatGPT {version}."
    ))
}
