use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    #[serde(default)]
    pub install_commands: Vec<String>,
    #[serde(default)]
    pub copy_files: Vec<String>,
}

fn git_stdout(args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;

    if !output.status.success() {
        return Err("not a git repository".into());
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Parent of `--git-common-dir` — used for `.wt/config.json` and copy paths (linked worktrees).
pub fn repo_root() -> Result<PathBuf, String> {
    let git_common = git_stdout(&["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
    Path::new(&git_common)
        .parent()
        .ok_or_else(|| "cannot determine repo root".to_string())
        .map(|p| p.to_path_buf())
}

/// `git rev-parse --show-toplevel` — used for the project folder name under WORKTREES_PATH.
pub fn repo_toplevel() -> Result<PathBuf, String> {
    let path = git_stdout(&["rev-parse", "--path-format=absolute", "--show-toplevel"])?;
    Ok(PathBuf::from(path))
}

pub fn load(repo_root: &Path) -> Option<Config> {
    let path = repo_root.join(".wt").join("config.json");
    let contents = fs::read_to_string(&path).ok()?;
    let config: Config = serde_json::from_str(&contents)
        .map_err(|e| eprintln!("wt: failed to parse {}: {e}", path.display()))
        .ok()?;
    Some(config)
}
