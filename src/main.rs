mod add;
mod config;
mod remove;
mod sanitize;

use std::env;
use std::process::{self, Command};

use clap::CommandFactory;
use clap::Parser;
use clap_complete::engine::ArgValueCandidates;
use clap_complete::env::CompleteEnv;

/// Git worktree wrapper with automatic path layout and setup.
///
/// Any subcommand other than `add` is passed through directly to `git worktree`:
///
///   wt list
///   wt remove <path>
///   wt prune
///
/// Environment:
///   WORKTREES_PATH   Default parent directory for worktrees. When set, `wt add <branch>`
///                    creates the worktree at $WORKTREES_PATH/<repo-name>/<sanitized-branch>.
///
/// .wt/config.json (at repo root):
///   {
///     "copyFiles":        [".env", "config/local.yaml"],
///     "installCommands":  ["uv sync", "npm install"]
///   }
///   Files are copied before install commands run. Both fields are optional.
///
/// For advanced git worktree add options (--detach, commit-ish, etc.) use git directly:
///   git worktree add ...
///
/// Zsh completions (optional):
///   echo 'source <(COMPLETE=zsh wt)' >> ~/.zshrc
#[derive(Parser)]
#[command(name = "wt", version, about, long_about = None)]
enum Cli {
    /// Create a worktree for <branch> and run setup
    #[command(long_about = "\
Create a worktree for <branch> and run setup.

If the branch does not exist it is created from the repo's default branch
(origin/HEAD, usually origin/main) after fetching it, so new work always
starts from the latest main rather than whatever is currently checked out.
Use --base <ref> to start from something else. An existing branch is
checked out as-is.

Path resolution (first match wins):
  -p <path>        Use this exact directory for the worktree.
  WORKTREES_PATH   Worktree at $WORKTREES_PATH/<repo-name>/<sanitized-branch>.
                   Branch characters like '/' become '-' in the directory name.
  (neither)        Error.

After a successful add (unless --no-setup):
  1. Files in 'copyFiles' (.wt/config.json) are copied from the main worktree.
  2. Commands in 'installCommands' (.wt/config.json) run inside the new worktree.
  Setup is skipped silently if .wt/config.json does not exist.

Examples:
  wt add my-feature
  wt add hotfix/login          # directory: <WORKTREES_PATH>/<repo>/hotfix-login
  wt add -p /tmp/scratch feat  # exact path, bypasses WORKTREES_PATH layout
  wt add --base origin/develop my-feat
  wt add --no-setup my-feat
")]
    Add {
        /// Exact filesystem path for the new worktree
        #[arg(short = 'p', long = "path")]
        path: Option<String>,

        /// Ref to create the new branch from (default: origin/HEAD, i.e. origin/main)
        #[arg(long)]
        base: Option<String>,

        /// Do not run .wt/config.json setup (copyFiles + installCommands)
        #[arg(long)]
        no_setup: bool,

        /// Branch name to check out (created if it doesn't exist)
        branch: String,
    },

    /// Remove a worktree and its local branch (supports regular and squash merges)
    #[command(long_about = "\
Remove a worktree and its local branch.

Verifies the remote branch has been deleted and the branch is merged into the
default branch (both regular merges and squash merges are detected). Pass
-f/--force to remove an unmerged, dirty, or still-on-remote worktree and branch.
")]
    Remove {
        /// Force removal even if the branch is unmerged, still on remote, or the worktree is dirty
        #[arg(short = 'f', long)]
        force: bool,

        /// Branch name whose worktree should be removed
        #[arg(add = ArgValueCandidates::new(remove::worktree_branch_candidates))]
        branch: String,
    },
}

fn main() {
    CompleteEnv::with_factory(|| Cli::command()).complete();

    let raw_args: Vec<String> = env::args().collect();

    // If no subcommand or unrecognized subcommand, pass through to git worktree.
    // We detect this by checking if the first real arg (after the binary name) is
    // something clap would not parse successfully.
    if raw_args.len() < 2 {
        passthrough(&[]);
    }

    let first = &raw_args[1];

    match first.as_str() {
        "add" | "remove" | "-h" | "--help" | "-V" | "--version" => {
            let cli = Cli::parse();
            match cli {
                Cli::Add {
                    path,
                    base,
                    no_setup,
                    branch,
                } => {
                    add::run(add::AddArgs {
                        branch,
                        path,
                        base,
                        no_setup,
                    });
                }
                Cli::Remove { force, branch } => {
                    remove::run(remove::RemoveArgs { branch, force });
                }
            }
        }
        _ => passthrough(&raw_args[1..]),
    }
}

fn passthrough(args: &[String]) -> ! {
    let status = Command::new("git")
        .arg("worktree")
        .args(args)
        .status()
        .unwrap_or_else(|e| {
            eprintln!("wt: failed to run git: {e}");
            process::exit(1);
        });
    process::exit(status.code().unwrap_or(1));
}
