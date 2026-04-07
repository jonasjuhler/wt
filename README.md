# wt

A small shell wrapper around `git worktree` with a simplified `wt add` command, optional `.wtscript` hook, and opening new worktrees in [Cursor](https://cursor.com/).

## Install

Make the script executable and put it on your `PATH`:

```bash
chmod +x wt
ln -s "$(pwd)/wt" ~/.local/bin/wt   # or another directory on PATH
```

## Usage

```text
wt [-h | --help]
wt <git-worktree-args>...    # same as: git worktree <args>

wt add [options] <branch>
```

- **Passthrough:** Any subcommand other than `add` is forwarded to `git worktree` (e.g. `wt list`, `wt remove <path>`).
- **`wt add`:** Creates a worktree for `<branch>` and runs `cursor <path>` unless `--no-cursor` is set. If the branch does not exist yet, it is created from the current `HEAD`; if it already exists, it is checked out in the new worktree.

### Where the worktree is created

1. **`wt add -p <path> <branch>`** — use `<path>` as the exact directory for the worktree.
2. **`wt add <branch>`** — requires **`WORKTREES_PATH`**. The worktree is created at `$WORKTREES_PATH/<branch>`.

If neither `-p` nor `WORKTREES_PATH` is set, `wt add` prints an error.

### Options for `wt add`

| Flag | Meaning |
|------|---------|
| `-p <path>` | Exact path for the new worktree |
| `--no-cursor` | Do not launch Cursor |
| `--no-script` | Do not run `.wtscript` after a successful add |

### `.wtscript`

If a file named `.wtscript` exists at the repository root (the directory that contains the shared `.git` directory), it is executed with `bash` after a successful `wt add`. The working directory is the new worktree. Use it for installs, env setup, etc.

See [`.wtscript.example`](.wtscript.example) for a starting point.

### Help

```bash
wt -h
wt --help
```

## Examples

```bash
export WORKTREES_PATH=~/worktrees
wt add feature/login
wt add -p /tmp/scratch-login feature/login
wt add --no-cursor docs-refresh
wt list
```

Advanced `git worktree add` usage (detach, specific commits, etc.) is still done with plain Git:

```bash
git worktree add ...
```
