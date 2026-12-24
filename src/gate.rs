//! Runs a configured gate and keeps its output. The exit code is the evidence.

use std::fs::File;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use anyhow::{Context, Result};

use crate::config::Gate;
use crate::lock;
use crate::store::GateRun;

pub fn run(name: &str, gate: &Gate, dir: &Path, log: &Path, locks: &Path) -> Result<GateRun> {
    if let Some(parent) = log.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _lock = match &gate.lock {
        Some(l) => Some(lock::acquire(locks, l, |who| {
            eprintln!("gate {name}: waiting for lock `{l}`, held by {who}");
        })?),
        None => None,
    };
    let out = File::create(log).with_context(|| format!("create {}", log.display()))?;
    let started = Instant::now();
    let status = Command::new("/bin/sh")
        .args(["-c", &gate.run])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out)
        .status()
        .with_context(|| format!("start gate {name}"))?;
    Ok(GateRun {
        gate: name.into(),
        // A gate killed by a signal has no exit code; it certainly did not pass.
        exit_code: status.code().unwrap_or(-1),
        ms: started.elapsed().as_millis() as i64,
        log: log.into(),
    })
}

/// The end of a log, where a failure usually explains itself.
pub fn tail(log: &Path, lines: usize) -> String {
    let text = std::fs::read(log).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let all: Vec<&str> = text.trim_end().lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exit_code_and_both_streams_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("logs/x.log");
        let gate = Gate {
            run: "pwd; echo oops >&2; exit 3".into(),
            lock: None,
        };
        let r = run("x", &gate, dir.path(), &log, dir.path()).unwrap();
        assert_eq!(r.exit_code, 3);
        assert_eq!(tail(&log, 1), "oops");
        let killed = Gate {
            run: "kill -9 $$".into(),
            lock: None,
        };
        let r = run("x", &killed, dir.path(), &log, dir.path()).unwrap();
        assert_ne!(r.exit_code, 0);
    }
}
