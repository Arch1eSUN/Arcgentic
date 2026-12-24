use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn command(repo: &Path, program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.current_dir(repo)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    cmd
}

fn git(repo: &Path, args: &[&str]) {
    assert!(command(repo, "git").args(args).status().unwrap().success());
}

fn surface(repo: &Path) -> String {
    let out = command(repo, env!("CARGO_BIN_EXE_arcgentic"))
        .arg("surface")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn empty_repository() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "--template="]);
    assert_eq!(
        surface(dir.path()),
        "Gates: none (no arcgentic.toml)\nBaselines: none\nGit hooks: none\nCI: none\n"
    );
}

#[test]
fn lists_existing_checks_without_running_them() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q", "--template="]);
    fs::write(
        repo.join("arcgentic.toml"),
        "[gates.test]\nrun = 'touch ran'\nlock = 'machine'\n[gates.lint]\nrun = 'check'",
    )
    .unwrap();
    for file in [
        "BaseLine.txt",
        "data/a.SNAP",
        "data/b.Snapshot",
        "baseline/ignore.txt",
        ".github/workflows/a.yml",
        ".github/workflows/b.yaml",
        ".github/workflows/nested/ignore.yml",
        ".gitlab-ci.yml",
    ] {
        let path = repo.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    git(repo, &["add", "."]);
    fs::write(repo.join("untracked.snap"), "").unwrap();
    git(repo, &["config", "core.hooksPath", "custom"]);
    fs::create_dir_all(repo.join("custom/subdir")).unwrap();
    for hook in ["pre-commit", "post-commit.sample"] {
        let path = repo.join("custom").join(hook);
        fs::write(&path, "#!/bin/sh\ntouch ran\n").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(repo.join("custom/disabled"), "").unwrap();
    assert_eq!(
        surface(repo),
        "Gates:
  lint: check (lock: none)
  test: touch ran (lock: machine)
Baselines:
  BaseLine.txt
  data/a.SNAP
  data/b.Snapshot
Git hooks:
  pre-commit
CI:
  .github/workflows/a.yml
  .github/workflows/b.yaml
  .gitlab-ci.yml
"
    );
    assert!(!repo.join("ran").exists());

    fs::write(repo.join("arcgentic.toml"), "[").unwrap();
    let out = command(repo, env!("CARGO_BIN_EXE_arcgentic"))
        .arg("surface")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("arcgentic.toml"));
}
