use std::path::Path;
use std::process::{self, Command};

use clap_complete::engine::CompletionCandidate;

pub struct RemoveArgs {
    pub branch: String,
    pub force: bool,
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
    names.into_iter().map(CompletionCandidate::new).collect()
}

pub fn run(args: RemoveArgs) {
    if let Err(msg) = run_in(Path::new("."), &args) {
        if !msg.is_empty() {
            eprintln!("wt: {msg}");
        }
        process::exit(1);
    }
}

fn run_in(dir: &Path, args: &RemoveArgs) -> Result<(), String> {
    let branch = &args.branch;
    let path = find_worktree_path(dir, branch)?;
    let has_origin = git_stdout(dir, &["remote", "get-url", "origin"]).is_some();

    if !args.force {
        if has_origin {
            check_remote_deleted(dir, branch)?;
            fetch_and_prune(dir)?;
        }
        let base = resolve_default_ref(dir, has_origin)?;
        if !is_branch_merged(dir, branch, &base) {
            return Err(format!(
                "branch '{branch}' is not merged into {base} — use -f/--force to remove anyway"
            ));
        }
    }

    remove_worktree(dir, &path, args.force)?;
    delete_local_branch(dir, branch)?;

    if args.force && has_origin {
        let _ = fetch_and_prune(dir);
    }

    Ok(())
}

fn git_cmd(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir).args(args);
    cmd
}

fn git_stdout(dir: &Path, args: &[&str]) -> Option<String> {
    let out = git_cmd(dir, args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn git_status_ok(dir: &Path, args: &[&str]) -> bool {
    git_cmd(dir, args)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn ref_exists(dir: &Path, full_ref: &str) -> bool {
    git_status_ok(dir, &["show-ref", "--verify", "--quiet", full_ref])
}

/// Resolve the default branch ref (preferring `origin/<default>` when available).
fn resolve_default_ref(dir: &Path, has_origin: bool) -> Result<String, String> {
    let default_name = git_stdout(
        dir,
        &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"],
    )
    .and_then(|r| r.strip_prefix("refs/remotes/origin/").map(String::from))
    .or_else(|| {
        ["main", "master"]
            .iter()
            .find(|n| {
                ref_exists(dir, &format!("refs/remotes/origin/{n}"))
                    || ref_exists(dir, &format!("refs/heads/{n}"))
            })
            .map(|n| n.to_string())
    })
    .ok_or_else(|| "cannot determine default branch — use -f/--force to remove anyway".to_string())?;

    if has_origin && ref_exists(dir, &format!("refs/remotes/origin/{default_name}")) {
        return Ok(format!("origin/{default_name}"));
    }
    if ref_exists(dir, &format!("refs/heads/{default_name}")) {
        return Ok(default_name);
    }

    Err(format!(
        "no ref found for default branch '{default_name}' — use -f/--force to remove anyway"
    ))
}

/// Returns true if all changes on `branch` are already present in `base` —
/// via regular merge (`is-ancestor`), individual commit match (`git cherry`),
/// squash merge (`git cherry` against a synthetic squash commit), or
/// tree-equivalent 3-way merge (`git merge-tree --write-tree`).
fn is_branch_merged(dir: &Path, branch: &str, base: &str) -> bool {
    if git_status_ok(dir, &["merge-base", "--is-ancestor", branch, base]) {
        return true;
    }

    // Rebased/cherry-picked branches: every individual commit's patch-id is in base.
    if let Some(cherry) = git_stdout(dir, &["cherry", base, branch]) {
        if !cherry.is_empty() && cherry.lines().all(|line| line.starts_with("- ")) {
            return true;
        }
    }

    // Squash-merged branches: synthesize a temporary dangling commit holding the
    // branch's squashed diff against merge-base and match its patch-id via `git cherry`.
    if let (Some(merge_base), Some(tree)) = (
        git_stdout(dir, &["merge-base", base, branch]),
        git_stdout(dir, &["rev-parse", &format!("{branch}^{{tree}}")]),
    ) {
        if git_stdout(dir, &["rev-parse", &format!("{merge_base}^{{tree}}")]).as_deref()
            == Some(tree.as_str())
        {
            return true;
        }

        if let Some(dangling) = git_stdout(
            dir,
            &[
                "-c",
                "user.name=wt",
                "-c",
                "user.email=wt@local",
                "commit-tree",
                &tree,
                "-p",
                &merge_base,
                "-m",
                "_",
            ],
        ) {
            if let Some(cherry) = git_stdout(dir, &["cherry", base, &dangling]) {
                if cherry.starts_with("- ") {
                    return true;
                }
            }
        }
    }

    // Tree-equivalence fallback: 3-way merging branch into base produces no diff.
    if let (Some(base_tree), Some(merged_tree)) = (
        git_stdout(dir, &["rev-parse", &format!("{base}^{{tree}}")]),
        git_stdout(dir, &["merge-tree", "--write-tree", base, branch]),
    ) {
        if merged_tree.lines().next() == Some(base_tree.as_str()) {
            return true;
        }
    }

    false
}

/// Fail if the remote branch still exists (i.e. not yet deleted on remote).
fn check_remote_deleted(dir: &Path, branch: &str) -> Result<(), String> {
    // git ls-remote --exit-code --heads origin <branch>
    // exits 0  → ref exists on remote → unsafe
    // exits 2  → ref not found        → safe to proceed
    // other    → git error            → propagate
    let output = git_cmd(
        dir,
        &["ls-remote", "--exit-code", "--heads", "origin", branch],
    )
    .output()
    .map_err(|e| format!("failed to run git: {e}"))?;

    match output.status.code() {
        Some(0) => Err(format!(
            "branch '{branch}' still exists on remote — delete it after merging first (or use -f/--force)"
        )),
        Some(2) => Ok(()),
        _ => Err("git ls-remote failed".to_string()),
    }
}

/// Parse `git worktree list --porcelain` to find the filesystem path for the branch.
fn find_worktree_path(dir: &Path, branch: &str) -> Result<String, String> {
    let output = git_cmd(dir, &["worktree", "list", "--porcelain"])
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;

    if !output.status.success() {
        return Err("git worktree list failed".to_string());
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
                return Ok(path.to_string());
            }
        }
    }

    Err(format!("no worktree found for branch '{branch}'"))
}

fn remove_worktree(dir: &Path, path: &str, force: bool) -> Result<(), String> {
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(path);

    let status = git_cmd(dir, &args)
        .status()
        .map_err(|e| format!("failed to run git: {e}"))?;

    if !status.success() {
        return Err(String::new());
    }
    Ok(())
}

fn delete_local_branch(dir: &Path, branch: &str) -> Result<(), String> {
    let status = git_cmd(dir, &["branch", "-D", branch])
        .status()
        .map_err(|e| format!("failed to run git: {e}"))?;

    if !status.success() {
        return Err(String::new());
    }
    Ok(())
}

fn fetch_and_prune(dir: &Path) -> Result<(), String> {
    let status = git_cmd(dir, &["fetch", "--prune", "origin"])
        .status()
        .map_err(|e| format!("failed to run git: {e}"))?;

    if !status.success() {
        return Err(String::new());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TestRepo {
        root: PathBuf,
        remote: PathBuf,
        local: PathBuf,
    }

    impl TestRepo {
        fn new(name: &str) -> Self {
            let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "wt-test-{}-{}-{}",
                std::process::id(),
                name,
                id
            ));
            let _ = fs::remove_dir_all(&root);
            let remote = root.join("origin.git");
            let local = root.join("repo");
            fs::create_dir_all(&remote).unwrap();
            fs::create_dir_all(&local).unwrap();

            run_git(&remote, &["init", "--bare", "--initial-branch=main"]);
            run_git(&local, &["init", "--initial-branch=main"]);
            run_git(&local, &["config", "user.name", "Test"]);
            run_git(&local, &["config", "user.email", "test@example.com"]);
            run_git(&local, &["remote", "add", "origin", remote.to_str().unwrap()]);

            fs::write(local.join("README.md"), "hello\n").unwrap();
            run_git(&local, &["add", "README.md"]);
            run_git(&local, &["commit", "-m", "initial"]);
            run_git(&local, &["push", "-u", "origin", "main"]);
            run_git(&local, &["remote", "set-head", "origin", "main"]);

            Self {
                root,
                remote,
                local,
            }
        }

        fn add_worktree(&self, branch: &str) -> PathBuf {
            let wt_path = self.root.join(format!("wt-{branch}"));
            run_git(
                &self.local,
                &[
                    "worktree",
                    "add",
                    "--no-track",
                    "-b",
                    branch,
                    wt_path.to_str().unwrap(),
                    "origin/main",
                ],
            );
            wt_path
        }

        /// Simulate a remote commit on origin/main via a separate clone so local `main` stays stale.
        fn clone_remote(&self, label: &str) -> PathBuf {
            let clone = self.root.join(label);
            run_git(
                &self.root,
                &[
                    "clone",
                    self.remote.to_str().unwrap(),
                    clone.to_str().unwrap(),
                ],
            );
            run_git(&clone, &["config", "user.name", "Test"]);
            run_git(&clone, &["config", "user.email", "test@example.com"]);
            clone
        }
    }

    impl Drop for TestRepo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn run_git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .expect("failed to execute git");
        assert!(
            out.status.success(),
            "git {:?} in {} failed:\nstdout: {}\nstderr: {}",
            args,
            dir.display(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn removes_squash_merged_branch_even_when_local_main_is_stale_and_later_commits_touch_same_file()
    {
        let repo = TestRepo::new("squash");
        let wt = repo.add_worktree("feat-squash");

        // Two commits on the feature branch.
        fs::write(wt.join("feature.txt"), "line 1\n").unwrap();
        run_git(&wt, &["add", "feature.txt"]);
        run_git(&wt, &["commit", "-m", "part 1"]);

        fs::write(wt.join("feature.txt"), "line 1\nline 2\n").unwrap();
        run_git(&wt, &["add", "feature.txt"]);
        run_git(&wt, &["commit", "-m", "part 2"]);

        run_git(&wt, &["push", "-u", "origin", "feat-squash"]);

        // Simulate GitHub squash-merge + branch deletion on remote (local main stays stale).
        let remote_clone = repo.clone_remote("gh");
        run_git(&remote_clone, &["merge", "--squash", "origin/feat-squash"]);
        run_git(&remote_clone, &["commit", "-m", "Squashed feat-squash (#1)"]);
        // Also land a subsequent commit modifying the exact same file on origin/main.
        fs::write(remote_clone.join("feature.txt"), "line 1\nline 2 edited\n").unwrap();
        run_git(&remote_clone, &["add", "feature.txt"]);
        run_git(&remote_clone, &["commit", "-m", "later edit on main"]);
        run_git(&remote_clone, &["push", "origin", "main"]);
        run_git(&remote_clone, &["push", "origin", "--delete", "feat-squash"]);

        let res = run_in(
            &repo.local,
            &RemoveArgs {
                branch: "feat-squash".to_string(),
                force: false,
            },
        );
        assert!(res.is_ok(), "expected squash-merged branch to remove cleanly: {res:?}");
        assert!(!wt.exists(), "worktree directory should be deleted");
        assert!(
            !ref_exists(&repo.local, "refs/heads/feat-squash"),
            "local branch should be deleted"
        );
    }

    #[test]
    fn removes_regularly_merged_branch() {
        let repo = TestRepo::new("regular");
        let wt = repo.add_worktree("feat-regular");

        fs::write(wt.join("regular.txt"), "ok\n").unwrap();
        run_git(&wt, &["add", "regular.txt"]);
        run_git(&wt, &["commit", "-m", "add regular"]);
        run_git(&wt, &["push", "-u", "origin", "feat-regular"]);

        let remote_clone = repo.clone_remote("gh");
        run_git(&remote_clone, &["merge", "--no-ff", "origin/feat-regular", "-m", "Merge PR"]);
        run_git(&remote_clone, &["push", "origin", "main"]);
        run_git(&remote_clone, &["push", "origin", "--delete", "feat-regular"]);

        let res = run_in(
            &repo.local,
            &RemoveArgs {
                branch: "feat-regular".to_string(),
                force: false,
            },
        );
        assert!(res.is_ok(), "expected regular-merged branch to remove cleanly: {res:?}");
        assert!(!wt.exists());
        assert!(!ref_exists(&repo.local, "refs/heads/feat-regular"));
    }

    #[test]
    fn refuses_unmerged_branch_without_deleting_worktree() {
        let repo = TestRepo::new("unmerged");
        let wt = repo.add_worktree("feat-unmerged");

        fs::write(wt.join("wip.txt"), "work in progress\n").unwrap();
        run_git(&wt, &["add", "wip.txt"]);
        run_git(&wt, &["commit", "-m", "wip"]);

        let res = run_in(
            &repo.local,
            &RemoveArgs {
                branch: "feat-unmerged".to_string(),
                force: false,
            },
        );
        assert!(res.is_err(), "unmerged branch should be rejected");
        assert!(
            res.unwrap_err().contains("not merged"),
            "error should explain branch is not merged"
        );
        assert!(wt.exists(), "worktree must NOT be deleted when branch is unmerged");
        assert!(
            ref_exists(&repo.local, "refs/heads/feat-unmerged"),
            "local branch must remain intact"
        );
    }

    #[test]
    fn refuses_when_remote_branch_still_exists() {
        let repo = TestRepo::new("remote-exists");
        let wt = repo.add_worktree("feat-open");

        fs::write(wt.join("open.txt"), "open\n").unwrap();
        run_git(&wt, &["add", "open.txt"]);
        run_git(&wt, &["commit", "-m", "open"]);
        run_git(&wt, &["push", "-u", "origin", "feat-open"]);

        let res = run_in(
            &repo.local,
            &RemoveArgs {
                branch: "feat-open".to_string(),
                force: false,
            },
        );
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("still exists on remote"));
        assert!(wt.exists());
        assert!(ref_exists(&repo.local, "refs/heads/feat-open"));
    }

    #[test]
    fn force_removes_unmerged_dirty_branch_even_with_remote_present() {
        let repo = TestRepo::new("force");
        let wt = repo.add_worktree("feat-force");

        fs::write(wt.join("wip.txt"), "committed\n").unwrap();
        run_git(&wt, &["add", "wip.txt"]);
        run_git(&wt, &["commit", "-m", "wip"]);
        run_git(&wt, &["push", "-u", "origin", "feat-force"]);
        // Also leave an uncommitted dirty edit.
        fs::write(wt.join("wip.txt"), "dirty edit\n").unwrap();

        let res = run_in(
            &repo.local,
            &RemoveArgs {
                branch: "feat-force".to_string(),
                force: true,
            },
        );
        assert!(res.is_ok(), "force remove should succeed: {res:?}");
        assert!(!wt.exists());
        assert!(!ref_exists(&repo.local, "refs/heads/feat-force"));
    }

    #[test]
    fn removes_rebased_multi_commit_branch() {
        let repo = TestRepo::new("rebased");
        let wt = repo.add_worktree("feat-rebased");

        fs::write(wt.join("a.txt"), "a\n").unwrap();
        run_git(&wt, &["add", "a.txt"]);
        run_git(&wt, &["commit", "-m", "add a"]);

        fs::write(wt.join("b.txt"), "b\n").unwrap();
        run_git(&wt, &["add", "b.txt"]);
        run_git(&wt, &["commit", "-m", "add b"]);
        run_git(&wt, &["push", "-u", "origin", "feat-rebased"]);

        // Advance origin/main and rebase feat-rebased onto it on remote.
        let remote_clone = repo.clone_remote("gh");
        fs::write(remote_clone.join("other.txt"), "other\n").unwrap();
        run_git(&remote_clone, &["add", "other.txt"]);
        run_git(&remote_clone, &["commit", "-m", "other change"]);
        run_git(&remote_clone, &["checkout", "-b", "rebased", "origin/feat-rebased"]);
        run_git(&remote_clone, &["rebase", "main"]);
        run_git(&remote_clone, &["checkout", "main"]);
        run_git(&remote_clone, &["merge", "--ff-only", "rebased"]);
        run_git(&remote_clone, &["push", "origin", "main"]);
        run_git(&remote_clone, &["push", "origin", "--delete", "feat-rebased"]);

        let res = run_in(
            &repo.local,
            &RemoveArgs {
                branch: "feat-rebased".to_string(),
                force: false,
            },
        );
        assert!(res.is_ok(), "expected rebased branch to remove cleanly: {res:?}");
        assert!(!wt.exists());
        assert!(!ref_exists(&repo.local, "refs/heads/feat-rebased"));
    }

    #[test]
    fn refuses_dirty_worktree_on_merged_branch_without_deleting_branch() {
        let repo = TestRepo::new("dirty-merged");
        let wt = repo.add_worktree("feat-dirty");

        fs::write(wt.join("done.txt"), "done\n").unwrap();
        run_git(&wt, &["add", "done.txt"]);
        run_git(&wt, &["commit", "-m", "done"]);
        run_git(&wt, &["push", "-u", "origin", "feat-dirty"]);

        let remote_clone = repo.clone_remote("gh");
        run_git(&remote_clone, &["merge", "--squash", "origin/feat-dirty"]);
        run_git(&remote_clone, &["commit", "-m", "Squash feat-dirty"]);
        run_git(&remote_clone, &["push", "origin", "main"]);
        run_git(&remote_clone, &["push", "origin", "--delete", "feat-dirty"]);

        // Uncommitted edit in the worktree should stop removal without -f.
        fs::write(wt.join("done.txt"), "unsaved edit\n").unwrap();

        let res = run_in(
            &repo.local,
            &RemoveArgs {
                branch: "feat-dirty".to_string(),
                force: false,
            },
        );
        assert!(res.is_err(), "dirty worktree must fail without --force");
        assert!(wt.exists());
        assert!(ref_exists(&repo.local, "refs/heads/feat-dirty"));
    }
}
