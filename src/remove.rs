use std::process::{self, Command};

use clap_complete::engine::CompletionCandidate;

pub struct RemoveArgs {
    pub branch: String,
}

/// Branch names that have an active worktree (for shell completion).
pub fn worktree_branch_candidates() -> Vec<CompletionCandidate> {
    let output = match Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .output()
    {
        Ok(o) if o.status.success() => o,
        _ => return Vec::new(),
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let prefix = "branch refs/heads/";
    let mut names: Vec<String> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix(prefix))
        .filter(|name| *name != "HEAD")
        .map(String::from)
        .collect();

    names.sort();
    names
        .into_iter()
        .map(CompletionCandidate::new)
        .collect()
}

pub fn run(args: RemoveArgs) {
    let branch = &args.branch;

    check_remote_deleted(branch);
    let path = find_worktree_path(branch);
    remove_worktree(&path);
    delete_local_branch(branch);
    prune_remote_refs();
}

/// Fail if the remote branch still exists (i.e. not yet deleted on remote).
fn check_remote_deleted(branch: &str) {
    // git ls-remote --exit-code --heads origin <branch>
    // exits 0  → ref exists on remote → unsafe
    // exits 2  → ref not found        → safe to proceed
    // other    → git error            → propagate
    let status = Command::new("git")
        .args(["ls-remote", "--exit-code", "--heads", "origin", branch])
        .status()
        .unwrap_or_else(|e| {
            eprintln!("wt: failed to run git: {e}");
            process::exit(1);
        });

    match status.code() {
        Some(0) => {
            eprintln!(
                "wt: branch '{branch}' still exists on remote — delete it after merging first"
            );
            process::exit(1);
        }
        Some(2) => {} // not found — good
        _ => {
            eprintln!("wt: git ls-remote failed");
            process::exit(1);
        }
    }
}

/// Parse `git worktree list --porcelain` to find the filesystem path for the branch.
fn find_worktree_path(branch: &str) -> String {
    let output = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .output()
        .unwrap_or_else(|e| {
            eprintln!("wt: failed to run git: {e}");
            process::exit(1);
        });

    if !output.status.success() {
        eprintln!("wt: git worktree list failed");
        process::exit(1);
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let target_ref = format!("refs/heads/{branch}");

    // Porcelain format: blank-line-separated blocks, each starting with "worktree <path>"
    // followed by lines like "HEAD <sha>", "branch refs/heads/<name>", etc.
    let mut current_path: Option<&str> = None;
    for line in stdout.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            current_path = Some(path);
        } else if line == format!("branch {target_ref}") {
            if let Some(path) = current_path {
                return path.to_string();
            }
        }
    }

    eprintln!("wt: no worktree found for branch '{branch}'");
    process::exit(1);
}

fn remove_worktree(path: &str) {
    let status = Command::new("git")
        .args(["worktree", "remove", path])
        .status()
        .unwrap_or_else(|e| {
            eprintln!("wt: failed to run git: {e}");
            process::exit(1);
        });

    if !status.success() {
        process::exit(status.code().unwrap_or(1));
    }
}

fn delete_local_branch(branch: &str) {
    let status = Command::new("git")
        .args(["branch", "-d", branch])
        .status()
        .unwrap_or_else(|e| {
            eprintln!("wt: failed to run git: {e}");
            process::exit(1);
        });

    if !status.success() {
        process::exit(status.code().unwrap_or(1));
    }
}

fn prune_remote_refs() {
    let status = Command::new("git")
        .args(["fetch", "--prune"])
        .status()
        .unwrap_or_else(|e| {
            eprintln!("wt: failed to run git: {e}");
            process::exit(1);
        });

    if !status.success() {
        process::exit(status.code().unwrap_or(1));
    }
}
