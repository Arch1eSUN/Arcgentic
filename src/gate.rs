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
    let mut waiting_since = None;
    let _lock = match &gate.lock {
        Some(l) => Some(lock::acquire(locks, l, |who| {
            waiting_since = Some(Instant::now());
            eprintln!("gate {name}: waiting for lock `{l}`, held by {who}");
        })?),
        None => None,
    };
    let waited_ms = waiting_since.map_or(0, |start| start.elapsed().as_millis() as i64);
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
        waited_ms,
        log: log.into(),
    })
}

pub fn line(run: &GateRun, always_show_runtime: bool) -> String {
    let mut text = format!("gate {}: exit {}", run.gate, run.exit_code);
    let show_wait = run.waited_ms >= 50;
    if always_show_runtime || show_wait {
        text.push_str(&format!(" in {:.1}s", run.ms as f64 / 1000.0));
    }
    if show_wait {
        text.push_str(&format!(
            ", after waiting {:.1}s for its lock",
            run.waited_ms as f64 / 1000.0
        ));
    }
    format!("{text} ({})", run.log.display())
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
        assert_eq!(r.waited_ms, 0);
        assert_eq!(r.exit_code, 3);
        assert_eq!(tail(&log, 1), "oops");
        let killed = Gate {
            run: "kill -9 $$".into(),
            lock: None,
        };
        let r = run("x", &killed, dir.path(), &log, dir.path()).unwrap();
        assert_ne!(r.exit_code, 0);
    }

    #[test]
    fn lock_wait_is_separate_from_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let log = path.join("test.log");
        let gate = Gate {
            run: "true".into(),
            lock: Some("sim".into()),
        };
        let held = lock::acquire(path, "sim", |_| panic!("free")).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(250));
            drop(held);
        });
        let start = Instant::now();
        let r = run("test", &gate, path, &log, path).unwrap();
        let elapsed = start.elapsed().as_millis() as i64;
        release.join().unwrap();
        assert!(r.waited_ms >= 100, "{r:?}");
        assert!(r.ms + r.waited_ms <= elapsed, "{r:?}");
        assert_eq!(run("test", &gate, path, &log, path).unwrap().waited_ms, 0);
    }

    #[test]
    fn gate_lines_only_mention_a_wait_when_contended() {
        let mut r = GateRun {
            gate: "test".into(),
            exit_code: 0,
            ms: 41200,
            waited_ms: 0,
            log: "/log".into(),
        };
        assert_eq!(line(&r, true), "gate test: exit 0 in 41.2s (/log)");
        assert_eq!(line(&r, false), "gate test: exit 0 (/log)");
        r.waited_ms = 49;
        assert_eq!(line(&r, true), "gate test: exit 0 in 41.2s (/log)");
        assert_eq!(line(&r, false), "gate test: exit 0 (/log)");
        r.waited_ms = 50;
        let expected = "gate test: exit 0 in 41.2s, after waiting 0.1s for its lock (/log)";
        assert_eq!(line(&r, true), expected);
        assert_eq!(line(&r, false), expected);
        r.waited_ms = 12000;
        let expected = "gate test: exit 0 in 41.2s, after waiting 12.0s for its lock (/log)";
        assert_eq!(line(&r, true), expected);
        assert_eq!(line(&r, false), expected);
    }
}
