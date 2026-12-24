use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use anyhow::Result;

use crate::{config, git};

pub fn report(top: &Path) -> Result<String> {
    let mut gates = Vec::new();
    let configured = top.join(config::FILE).try_exists()?;
    if configured {
        for (name, gate) in config::Config::in_folder(top)?.gates {
            let lock = gate.lock.as_deref().unwrap_or("none");
            gates.push(format!("{name}: {} (lock: {lock})", gate.run));
        }
    }

    let mut baselines = Vec::new();
    let mut ci = Vec::new();
    for file in git::files(top, &["ls-files", "-z"])? {
        let name = file
            .rsplit('/')
            .next()
            .unwrap_or(&file)
            .to_ascii_lowercase();
        if name.contains("baseline") || name.ends_with(".snapshot") || name.ends_with(".snap") {
            baselines.push(file.clone());
        }
        if file == ".gitlab-ci.yml"
            || file.strip_prefix(".github/workflows/").is_some_and(|name| {
                !name.contains('/') && (name.ends_with(".yml") || name.ends_with(".yaml"))
            })
        {
            ci.push(file);
        }
    }

    let mut report = section("Gates", &gates);
    if !configured {
        report.push_str(" (no arcgentic.toml)");
    }
    Ok([
        report,
        section("Baselines", &baselines),
        section("Git hooks", &hooks(top)?),
        section("CI", &ci),
    ]
    .join("\n"))
}

fn section(title: &str, items: &[String]) -> String {
    if items.is_empty() {
        format!("{title}: none")
    } else {
        format!("{title}:\n  {}", items.join("\n  "))
    }
}

fn hooks(top: &Path) -> Result<Vec<String>> {
    // Git resolves core.hooksPath and the shared hooks directory for linked worktrees.
    let dir = top.join(git::run(top, &["rev-parse", "--git-path", "hooks"])?);
    let mut names = Vec::new();
    if dir.is_dir() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".sample") {
                continue;
            }
            let path = entry.path();
            if path.is_file() && path.metadata()?.permissions().mode() & 0o111 != 0 {
                names.push(name);
            }
        }
    }
    names.sort();
    Ok(names)
}
