use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

use crate::config;
use crate::sanitize;

pub struct AddArgs {
    pub branch: String,
    pub path: Option<String>,
    pub no_cursor: bool,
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

    create_worktree(&worktree_path, &args.branch);

    if !args.no_setup {
        if let Some(cfg) = config::load(&repo_root) {
            // Order is guaranteed: copyFiles first (e.g. .env), then installCommands
            // (e.g. uv sync) so installs can rely on copied files.
            copy_files(&cfg.copy_files, &repo_root, &worktree_path);
            run_install_commands(&cfg.install_commands, &worktree_path);
        }
    }

    if !args.no_cursor {
        open_cursor(&worktree_path);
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
    Command::new("git")
        .args([
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn create_worktree(path: &Path, branch: &str) {
    let status = if branch_exists(branch) {
        Command::new("git")
            .args(["worktree", "add"])
            .arg(path)
            .arg(branch)
            .status()
    } else {
        Command::new("git")
            .args(["worktree", "add", "-b", branch])
            .arg(path)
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

        if let Some(parent) = dst.parent() {
            if let Err(e) = fs::create_dir_all(parent) {
                eprintln!("wt: copyFiles: failed to create {}: {e}", parent.display());
                process::exit(1);
            }
        }

        if let Err(e) = fs::copy(&src, &dst) {
            eprintln!("wt: copyFiles: failed to copy {file}: {e}");
            process::exit(1);
        }

        eprintln!("wt: copied {file}");
    }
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

fn open_cursor(path: &Path) {
    if let Err(e) = Command::new("cursor").arg(path).spawn() {
        eprintln!("wt: failed to open cursor: {e}");
    }
}
