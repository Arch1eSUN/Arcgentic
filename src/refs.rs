//! `track-refs`: an index of the reference repositories a project studies. The commands
//! and the file format are the ones of 2.x, so an existing index goes on.

use std::collections::BTreeSet;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};
use serde_json::{Map, Value};

const HEADER: &str = "# references/INDEX.md — categorized scan-friendly index

> Gitignored reference material; do not import at runtime without explicit RT review.
";

#[derive(Subcommand)]
pub enum RefsCmd {
    /// Add a reference repository to the index
    Add {
        #[command(flatten)]
        source: Source,
        #[arg(long, default_value = "references/INDEX.md")]
        index: PathBuf,
        #[arg(long, default_value = "medium")]
        relevance: String,
    },
    /// Print a table row that credits what was used, and under which license
    Triplet {
        #[command(flatten)]
        source: Source,
    },
    /// Give every entry a relevance line for this ticket
    RefreshRelevance {
        #[arg(long, default_value = "references/INDEX.md")]
        index: PathBuf,
        #[arg(long, alias = "round")]
        ticket: String,
        #[arg(long, default_value = "none")]
        default_relevance: String,
    },
}

#[derive(Args)]
pub struct Source {
    /// Folder of the local copy
    repo_path: PathBuf,
    /// Such as rust-lang/log
    #[arg(long)]
    owner_repo: String,
    #[arg(long, alias = "round")]
    ticket: String,
    /// JSON object with `pattern_only`, `code_adapted`, `binary_vendored` or
    /// `imported_at_runtime` set to true
    #[arg(long)]
    usage_evidence: String,
}

pub fn run(command: RefsCmd) -> Result<String> {
    match command {
        RefsCmd::Add {
            source,
            index,
            relevance,
        } => {
            let block = Entry::read(&source)?.block(&source, &relevance);
            append(&index, &block)?;
            Ok(block)
        }
        RefsCmd::Triplet { source } => Ok(Entry::read(&source)?.table(&source)),
        RefsCmd::RefreshRelevance {
            index,
            ticket,
            default_relevance,
        } => {
            let changed = refresh(&index, &ticket, &default_relevance)?;
            Ok(format!(
                "track-refs refresh-relevance: {changed} blocks updated"
            ))
        }
    }
}

struct Entry {
    license: &'static str,
    /// How deep the use goes, from RT0 (studied) to RT3 (runs with the product).
    tier: &'static str,
    categories: String,
    description: String,
    key_paths: Vec<&'static str>,
}

impl Entry {
    fn read(source: &Source) -> Result<Self> {
        let dir = &source.repo_path;
        if !dir.is_dir() {
            bail!("{} is not a folder", dir.display());
        }
        let license = license(dir)?;
        Ok(Self {
            license,
            tier: tier(source, license)?,
            categories: categories(dir)?,
            description: description(dir)?,
            key_paths: ["README.md", "src", "tests", "docs"]
                .into_iter()
                .filter(|p| dir.join(p).exists())
                .collect(),
        })
    }

    fn block(&self, source: &Source, relevance: &str) -> String {
        let paths: String = if self.key_paths.is_empty() {
            "  - `README*` — inspect project overview\n".into()
        } else {
            self.key_paths
                .iter()
                .map(|p| format!("  - `{p}` — inspect for reusable shape\n"))
                .collect()
        };
        format!(
            "### `{}` (`{}/`, {license})\n- **CATEGORY**: {}\n- **Desc**: {}\n\
             - **{}-relevance**: {relevance}\n- **License + RT**: {license} + {}\n\
             - **Key paths**:\n{paths}",
            source.owner_repo,
            source.repo_path.display(),
            self.categories,
            self.description,
            source.ticket,
            self.tier,
            license = self.license,
        )
    }

    fn table(&self, source: &Source) -> String {
        format!(
            "| # | 用了哪个 | 为什么用 | 用了什么部分 | License + RT |\n|---|---|---|---|---|\n\
             | 1 | `{}` + `{}` | {} | {} | {} + {} |",
            source.owner_repo,
            self.key_paths.first().unwrap_or(&"README*"),
            self.description,
            self.categories,
            self.license,
            self.tier
        )
    }
}

fn tier(source: &Source, license: &str) -> Result<&'static str> {
    let evidence: Map<String, Value> = serde_json::from_str(&source.usage_evidence)
        .context("--usage-evidence must be a JSON object")?;
    let is = |key: &str| evidence.get(key).and_then(Value::as_bool) == Some(true);
    Ok(if is("imported_at_runtime") {
        "RT3"
    } else if is("binary_vendored") {
        "RT2"
    } else if is("code_adapted") && !license.contains("GPL") {
        "RT1"
    } else if is("code_adapted") || is("pattern_only") {
        "RT0"
    } else {
        bail!(
            "--usage-evidence does not say how {} was used",
            source.owner_repo
        )
    })
}

fn read_lossy(path: &Path) -> Result<Option<String>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("read {}", path.display())),
    }
}

fn license(dir: &Path) -> Result<&'static str> {
    // One license can mention another further down, so the first name in the file counts.
    const NAMES: [(&str, &str); 9] = [
        ("GNU AFFERO GENERAL PUBLIC LICENSE", "AGPL"),
        ("AGPL", "AGPL"),
        ("GNU LESSER GENERAL PUBLIC LICENSE", "LGPL"),
        ("LGPL", "LGPL"),
        ("GNU GENERAL PUBLIC LICENSE", "GPL"),
        ("GPL", "GPL"),
        ("MIT LICENSE", "MIT"),
        ("APACHE LICENSE", "Apache-2.0"),
        ("BSD", "BSD"),
    ];
    for file in ["LICENSE", "LICENSE.md", "LICENSE.txt", "COPYING"] {
        if let Some(text) = read_lossy(&dir.join(file))? {
            let text = text.to_uppercase();
            let first = NAMES
                .iter()
                .filter_map(|(name, label)| Some((text.find(name)?, *label)))
                .min_by_key(|(at, _)| *at);
            return Ok(first.map_or("UNKNOWN", |(_, label)| label));
        }
    }
    Ok("NOASSERTION")
}

fn description(dir: &Path) -> Result<String> {
    for file in ["README.md", "README"] {
        if let Some(text) = read_lossy(&dir.join(file))? {
            let mut lines = text.lines().map(|l| l.trim_matches([' ', '#', '\t']));
            if let Some(line) = lines.find(|l| !l.is_empty()) {
                return Ok(line.chars().take(120).collect());
            }
        }
    }
    Ok("Reference repository".into())
}

fn categories(dir: &Path) -> Result<String> {
    let mut suffixes = BTreeSet::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            // Links are not followed: they can lead out of the repository or in circles.
            if entry.file_type()?.is_dir() {
                if entry.file_name() != ".git" {
                    folders.push(entry.path());
                }
            } else if let Some(s) = entry.path().extension() {
                suffixes.insert(s.to_string_lossy().to_lowercase());
            }
        }
    }
    let has = |name: &str| dir.join(name).exists();
    let tags: Vec<&str> = [
        ("documentation", has("docs")),
        ("go", has("go.mod")),
        ("javascript", has("package.json")),
        ("markdown", suffixes.contains("md")),
        ("python", has("pyproject.toml") || suffixes.contains("py")),
        ("source-layout", has("src")),
        ("test-patterns", has("tests") || has("test")),
    ]
    .into_iter()
    .filter_map(|(tag, applies)| applies.then_some(tag))
    .collect();
    Ok(if tags.is_empty() {
        "uncategorized".into()
    } else {
        tags.join("; ")
    })
}

fn append(index: &Path, block: &str) -> Result<()> {
    if let Some(dir) = index.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(index)
        .with_context(|| format!("open {}", index.display()))?;
    if file.metadata()?.len() == 0 {
        file.write_all(HEADER.as_bytes())?;
    }
    write!(file, "\n{block}")?;
    Ok(())
}

fn refresh(index: &Path, ticket: &str, relevance: &str) -> Result<usize> {
    let text =
        std::fs::read_to_string(index).with_context(|| format!("read {}", index.display()))?;
    let marker = format!("**{ticket}-relevance**");
    let mut out = String::with_capacity(text.len());
    let mut changed = 0;
    let mut missing = false;
    for line in text.lines() {
        if line.starts_with("### `") {
            missing = true;
        } else if line.contains(&marker) {
            missing = false;
        } else if missing && line.starts_with("- **Key paths**:") {
            out.push_str(&format!("- {marker}: {relevance}\n"));
            missing = false;
            changed += 1;
        }
        out.push_str(line);
        out.push('\n');
    }
    if changed > 0 {
        std::fs::write(index, out)?;
    }
    Ok(changed)
}
