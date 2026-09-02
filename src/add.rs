use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

use crate::config;
use crate::sanitize;

pub struct AddArgs {
    pub branch: String,
    pub path: Option<String>,
    pub base: Option<String>,
    pub no_setup: bool,
}

pub fn run(args: AddArgs) {
    let repo_root = config::repo_root().unwrap_or_else(|e| {
        eprintln!("wt: {e}");
        process::exit(1);
    });

    let repo_toplevel = config::repo_toplevel().unwrap_or_else(|e| {
        eprintln!("wt: {e}");
        process::exit(1);
    });

    let worktree_path = resolve_path(&args.branch, args.path.as_deref(), &repo_toplevel);

    create_worktree(&worktree_path, &args.branch, args.base.as_deref());

    if !args.no_setup {
        if let Some(cfg) = config::load(&repo_root) {
            // Order is guaranteed: copyFiles first (e.g. .env), then installCommands
            // (e.g. uv sync) so installs can rely on copied files.
            copy_files(&cfg.copy_files, &repo_root, &worktree_path);
            run_install_commands(&cfg.install_commands, &worktree_path);
        }
    }
}

fn expand_tilde(path: &str) -> String {
    match path.strip_prefix('~') {
        Some(rest) => {
            let home = env::var("HOME").unwrap_or_else(|_| String::from("~"));
            format!("{home}{rest}")
        }
        None => path.to_string(),
    }
}

fn resolve_path(branch: &str, explicit: Option<&str>, repo_toplevel: &Path) -> PathBuf {
    if let Some(p) = explicit {
        return PathBuf::from(expand_tilde(p));
    }

    match env::var("WORKTREES_PATH") {
        Ok(base) => {
            let raw_project = repo_toplevel
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("repo");
            let project =
                sanitize::sanitize_path_segment(raw_project).unwrap_or_else(|_| "repo".to_string());

            let branch_seg = match sanitize::sanitize_path_segment(branch) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("wt: branch name {e}");
                    process::exit(1);
                }
            };

            PathBuf::from(expand_tilde(&base))
                .join(project)
                .join(branch_seg)
        }
        Err(_) => {
            eprintln!(
                "wt: set WORKTREES_PATH or use -p <path> to choose where the worktree is created"
            );
            process::exit(1);
        }
    }
}

fn branch_exists(branch: &str) -> bool {
    ref_exists(&format!("refs/heads/{branch}"))
}

fn ref_exists(full_ref: &str) -> bool {
    Command::new("git")
        .args(["show-ref", "--verify", "--quiet", full_ref])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn git_stdout(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Ref a new branch starts from. Explicit --base wins. Otherwise the repo's default
/// branch (origin/HEAD, else main/master), fetched so the worktree starts at the
/// latest remote state; falls back to the local branch when offline or without a remote.
fn resolve_base(explicit: Option<&str>) -> String {
    if let Some(b) = explicit {
        return b.to_string();
    }

    let default_name = git_stdout(&["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"])
        .and_then(|r| r.strip_prefix("refs/remotes/origin/").map(String::from))
        .or_else(|| {
            ["main", "master"]
                .iter()
                .find(|n| {
                    ref_exists(&format!("refs/remotes/origin/{n}"))
                        || ref_exists(&format!("refs/heads/{n}"))
                })
                .map(|n| n.to_string())
        })
        .unwrap_or_else(|| {
            eprintln!("wt: cannot determine default branch; use --base <ref>");
            process::exit(1);
        });

    let has_origin = git_stdout(&["remote", "get-url", "origin"]).is_some();
    if has_origin {
        let fetched = Command::new("git")
            .args(["fetch", "--quiet", "origin", &default_name])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !fetched {
            eprintln!("wt: fetch of origin/{default_name} failed, using local ref");
        }
        if ref_exists(&format!("refs/remotes/origin/{default_name}")) {
            return format!("origin/{default_name}");
        }
    }

    if ref_exists(&format!("refs/heads/{default_name}")) {
        return default_name;
    }

    eprintln!("wt: no ref found for default branch '{default_name}'; use --base <ref>");
    process::exit(1);
}

fn create_worktree(path: &Path, branch: &str, base: Option<&str>) {
    let status = if branch_exists(branch) {
        if base.is_some() {
            eprintln!("wt: branch '{branch}' already exists, ignoring --base");
        }
        Command::new("git")
            .args(["worktree", "add"])
            .arg(path)
            .arg(branch)
            .status()
    } else {
        let base = resolve_base(base);
        eprintln!("wt: creating '{branch}' from {base}");
        // --no-track: don't make the new branch track origin/main.
        Command::new("git")
            .args(["worktree", "add", "--no-track", "-b", branch])
            .arg(path)
            .arg(&base)
            .status()
    };

    match status {
        Ok(s) if s.success() => {}
        Ok(s) => process::exit(s.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("wt: failed to run git: {e}");
            process::exit(1);
        }
    }
}

fn copy_files(files: &[String], repo_root: &Path, worktree: &Path) {
    for file in files {
        let src = repo_root.join(file);
        let dst = worktree.join(file);

        if !src.exists() {
            eprintln!("wt: copyFiles: {file} not found in repo root, skipping");
            continue;
        }

        if src.is_dir() {
            copy_dir_recursive(&src, &dst, file);
        } else {
            copy_single_file(&src, &dst, file);
        }
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path, label: &str) {
    if let Err(e) = fs::create_dir_all(dst) {
        eprintln!("wt: copyFiles: failed to create {}: {e}", dst.display());
        process::exit(1);
    }
    let entries = match fs::read_dir(src) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("wt: copyFiles: failed to read dir {label}: {e}");
            process::exit(1);
        }
    };
    for entry in entries {
        let entry = entry.unwrap_or_else(|e| {
            eprintln!("wt: copyFiles: failed to read entry in {label}: {e}");
            process::exit(1);
        });
        let src_child = entry.path();
        let dst_child = dst.join(entry.file_name());
        let child_label = src_child.to_string_lossy();
        if src_child.is_dir() {
            copy_dir_recursive(&src_child, &dst_child, &child_label);
        } else {
            copy_single_file(&src_child, &dst_child, &child_label);
        }
    }
    eprintln!("wt: copied {label}/");
}

fn copy_single_file(src: &Path, dst: &Path, label: &str) {
    if let Some(parent) = dst.parent() {
        if let Err(e) = fs::create_dir_all(parent) {
            eprintln!("wt: copyFiles: failed to create {}: {e}", parent.display());
            process::exit(1);
        }
    }
    if let Err(e) = fs::copy(src, dst) {
        eprintln!("wt: copyFiles: failed to copy {label}: {e}");
        process::exit(1);
    }
    eprintln!("wt: copied {label}");
}

fn run_install_commands(commands: &[String], worktree: &Path) {
    for cmd in commands {
        eprintln!("wt: running: {cmd}");
        let status = Command::new("sh")
            .args(["-c", cmd])
            .current_dir(worktree)
            .status();

        match status {
            Ok(s) if s.success() => {}
            Ok(s) => {
                eprintln!("wt: command failed: {cmd}");
                process::exit(s.code().unwrap_or(1));
            }
            Err(e) => {
                eprintln!("wt: failed to run command: {e}");
                process::exit(1);
            }
        }
    }
}
