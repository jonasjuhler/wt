# wt

A Rust CLI wrapper around `git worktree` with a simplified `add` command and declarative post-setup via `.wt/config.json`.

## Install

```bash
cargo build --release
cp target/release/wt ~/.local/bin/   # or anywhere on your PATH
```

## Usage

```text
wt -h | --help
wt <subcommand> [args...]           # passed through to: git worktree (except add/remove)
wt add [--no-setup] [-p <path>] [--base <ref>] <branch>
wt remove [-f | --force] <branch>
```

Subcommands other than `add` and `remove` are forwarded directly to `git worktree` (e.g. `wt list`, `wt prune`).

### Zsh completions (optional)

Static completion (subcommands and flags) and dynamic completion for `wt remove` (branches that have a worktree) are available via `clap_complete`:

```bash
echo 'source <(COMPLETE=zsh wt)' >> ~/.zshrc
```

Re-source your shell or open a new terminal after installing `wt` on your `PATH`.

### `wt add`

Creates a worktree for `<branch>` and runs optional setup.

If `<branch>` doesn't exist yet, it is created from the repo's default branch, not from whatever is checked out where you run the command. `wt` reads `origin/HEAD` (falling back to `main`, then `master`), fetches it, and starts the new branch from `origin/<default>` with tracking disabled. Offline or without a remote it uses the local default branch instead. Pass `--base <ref>` to start from something else. An existing branch is checked out as-is.

**Where the worktree is created:**

| Scenario              | Worktree path              |
| --------------------- | -------------------------- |
| `-p /some/path` given | `/some/path` (exact)       |
| `WORKTREES_PATH` set  | `$WORKTREES_PATH/<repo-basename>/<sanitized-branch>` |
| Neither               | Error                      |

The branch name is sanitized for safe filesystem use: `/` and other special characters are replaced with `-`, consecutive dashes are collapsed, and leading/trailing `-`/`.` are trimmed. The raw branch name is still passed to Git unchanged. `-p` bypasses this layout entirely.

**Flags:**

| Flag          | Effect                                                     |
| ------------- | ---------------------------------------------------------- |
| `-p <path>`   | Exact filesystem path for the new worktree                 |
| `--base <ref>` | Ref to create a new branch from (default: `origin/HEAD`)  |
| `--no-setup`  | Skip `.wt/config.json` setup (copyFiles + installCommands) |

### `wt remove`

Removes the worktree for `<branch>` and deletes its local branch.

Before deleting anything, `wt` checks that `<branch>` has been deleted on `origin`, fetches and prunes `origin`, and verifies that `<branch>` is merged into the default branch — detecting regular merges, rebased/cherry-picked branches, and squash merges (even when local `main` is behind `origin/main` or later commits touched the same files). Pass `-f` / `--force` to remove an unmerged, dirty, or still-on-remote worktree and branch anyway.

### Examples

```bash
export WORKTREES_PATH=~/worktrees

wt add my-feature                          # worktree at ~/worktrees/myrepo/my-feature
wt add hotfix/max-games                    # worktree at ~/worktrees/myrepo/hotfix-max-games
wt add -p /tmp/scratch my-feature          # worktree at /tmp/scratch (exact, no sanitization)
wt add --base origin/develop my-feature    # branch off develop instead of main
wt add --no-setup my-feature               # skip config.json setup
wt list                                    # passthrough to git worktree list
```

## `.wt/config.json`

Place this file at the root of your repository (next to `.git`):

```json
{
  "installCommands": ["uv sync", "npm install"],
  "copyFiles": [".env", "config/local.yaml"]
}
```

After a successful `wt add`, setup runs in this order:

1. `**copyFiles**` -- each path (relative to repo root) is copied from the main worktree into the same location in the new worktree. Parent directories are created automatically. Entries can be files or folders; folders are copied recursively.
2. `**installCommands**` -- each command is run via `sh -c` with the working directory set to the new worktree. Execution stops on the first failure.

Copies always run before install commands so tools like `uv sync` or `npm install` can see files such as `.env` that were just copied in.

Both fields are optional. If `.wt/config.json` is missing, setup is silently skipped.

## Advanced usage

For features not covered by `wt add` (detach, specific commits, lock, etc.), use `git worktree add` directly.
