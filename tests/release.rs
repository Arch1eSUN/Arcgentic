//! What is published has to agree with the program.

use std::path::{Path, PathBuf};

use serde_json::Value;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).into()
}

fn json(file: &str) -> Value {
    serde_json::from_slice(&std::fs::read(root().join(file)).unwrap()).unwrap()
}

#[test]
fn every_package_has_the_version_of_the_program() {
    let version = env!("CARGO_PKG_VERSION");
    for file in [
        "package.json",
        ".claude-plugin/plugin.json",
        ".codex-plugin/plugin.json",
    ] {
        assert_eq!(json(file)["version"], version, "{file}");
    }
    let market = json(".claude-plugin/marketplace.json");
    assert_eq!(market["plugins"][0]["version"], version);
}

#[test]
fn a_final_version_sends_nobody_to_a_beta() {
    if env!("CARGO_PKG_VERSION").contains('-') {
        return;
    }
    for file in [
        "README.md",
        "README.zh-CN.md",
        "skills/lead/SKILL.md",
        "skills/lead/references/leading.md",
        "packaging/agensi/arcgentic/SKILL.md",
        "src/migrate.rs",
    ] {
        let text = std::fs::read_to_string(root().join(file)).unwrap();
        for beta in ["Arcgentic@v3", "blob/v3/", "3.0.0b", "3.0.0-beta"] {
            assert!(!text.contains(beta), "{file} still has {beta}");
        }
    }
}

#[test]
fn every_skill_can_be_loaded_and_its_links_lead_somewhere() {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(root().join("skills")).unwrap() {
        let dir = entry.unwrap().path();
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(dir.join("SKILL.md")).unwrap();
        let front = text.strip_prefix("---\n").unwrap();
        let (front, body) = front.split_once("\n---\n").unwrap();
        // Read as YAML: an unquoted `: ` in a description breaks the file for the apps.
        let front: Value = serde_saphyr::from_str(front).unwrap();
        assert_eq!(front["name"], name.as_str());
        let description = front["description"].as_str().unwrap();
        assert!(description.starts_with("Use when") && description.len() < 1024);
        for link in body.split("](").skip(1) {
            let target = link.split([')', '#']).next().unwrap();
            assert!(dir.join(target).is_file(), "{name}: {target}");
        }
        names.push(name);
    }
    names.sort();
    assert_eq!(names, ["lead", "review", "work", "wrap-up"]);
}

#[test]
fn the_manual_has_every_command() {
    let manual = std::fs::read_to_string(root().join("skills/lead/references/leading.md")).unwrap();
    let help = std::process::Command::new(env!("CARGO_BIN_EXE_arcgentic"))
        .arg("--help")
        .output()
        .unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    let (_, commands) = help.split_once("Commands:\n").unwrap();
    let (commands, _) = commands.split_once("\n\n").unwrap();
    let names: Vec<&str> = commands
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| *name != "help")
        .collect();
    assert!(names.contains(&"dispatch"), "{help}");
    for name in names {
        let row = format!("| `arcgentic {name}");
        assert!(manual.contains(&row), "no row for `{name}`");
    }
}
