// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package deploy

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

func status(g Git, ctx context.Context) (string, []GitStatusEntry, error) {
	out, err := g.run(ctx, nil, "status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all")
	if err != nil {
		return "", nil, err
	}
	return parseStatus(out)
}

// parseStatus reads porcelain v2 records, as -z writes them. A renamed
// or copied entry comes as two records, the new path and then the old
// one in a record of its own.
func parseStatus(out []byte) (string, []GitStatusEntry, error) {
	var branch string
	var entries []GitStatusEntry
	records := strings.Split(string(out), "\x00")
	for len(records) > 0 {
		record := records[0]
		records = records[1:]
		if name, ok := strings.CutPrefix(record, "# branch.head "); ok {
			branch = name
			if branch == "(detached)" {
				branch = "HEAD"
			}
			continue
		}
		if record == "" || strings.HasPrefix(record, "# ") {
			continue
		}
		switch record[0] {
		case '1':
			fields := strings.SplitN(record, " ", 9)
			if len(fields) != 9 || len(fields[1]) != 2 {
				return "", nil, fmt.Errorf("无法解析 git status 记录 %q", record)
			}
			entries = append(entries, statusEntry(fields[1], fields[8]))
		case '2':
			fields := strings.SplitN(record, " ", 10)
			if len(fields) != 10 || len(fields[1]) != 2 {
				return "", nil, fmt.Errorf("无法解析 git status 记录 %q", record)
			}
			if len(records) == 0 || records[0] == "" {
				return "", nil, fmt.Errorf("git status 改名缺少原路径 %q", record)
			}
			entry := statusEntry(fields[1], fields[9])
			if fields[1][0] == 'R' {
				entry.IndexFrom = records[0]
			} else if fields[1][1] == 'R' {
				entry.WorktreeFrom = records[0]
			}
			records = records[1:]
			entries = append(entries, entry)
		case 'u':
			fields := strings.SplitN(record, " ", 11)
			if len(fields) != 11 || len(fields[1]) != 2 {
				return "", nil, fmt.Errorf("无法解析 git status 记录 %q", record)
			}
			entry := statusEntry(fields[1], fields[10])
			entry.Unstaged = true
			entries = append(entries, entry)
		case '?':
			if len(record) < 3 {
				return "", nil, fmt.Errorf("无法解析 git status 记录 %q", record)
			}
			entries = append(entries, GitStatusEntry{Path: record[2:], Untracked: true})
		case '!':
			// Ignored files are not listed.
		default:
			return "", nil, fmt.Errorf("无法解析 git status 记录 %q", record)
		}
	}
	return branch, entries, nil
}

// statusEntry is one entry from its XY code and its path.
func statusEntry(xy, path string) GitStatusEntry {
	entry := GitStatusEntry{Path: path}
	entry.Staged = xy[0] != '.'
	entry.Unstaged = xy[1] != '.'
	entry.Deleted = xy[0] == 'D' || xy[1] == 'D'
	return entry
}

func gitDiff(g Git, ctx context.Context, entry GitStatusEntry, staged bool) (string, error) {
	args := []string{"--literal-pathspecs", "diff", "--no-color", "--no-ext-diff"}
	untracked := entry.Untracked && !staged && entry.Path != ""
	switch {
	case untracked:
		args = append(args, "--no-index", "--", os.DevNull, entry.Path)
	case staged:
		args = append(args, "--cached")
	}
	if !untracked && entry.Path != "" {
		args = append(args, "--")
		args = append(args, entry.Paths(staged)...)
	}
	out, err := g.run(ctx, nil, args...)
	var exit *exec.ExitError
	if untracked && len(out) > 0 && errors.As(err, &exit) && exit.ExitCode() == 1 {
		err = nil // git diff --no-index returns 1 for differences.
	}
	return string(out), err
}

func stage(g Git, ctx context.Context, paths ...string) error {
	if len(paths) == 0 {
		return errors.New("未选择 Git 路径")
	}
	_, err := g.run(ctx, nil, append([]string{"--literal-pathspecs", "add", "--"}, paths...)...)
	return err
}

// unstage restores the index entry from HEAD. Before the first commit
// there is no HEAD to restore from; reset then drops the entries alone,
// which is the same thing for an index without a parent.
func unstage(g Git, ctx context.Context, paths ...string) error {
	if len(paths) == 0 {
		return errors.New("未选择 Git 路径")
	}
	_, err := g.run(ctx, nil, append([]string{"--literal-pathspecs", "restore", "--staged", "--"}, paths...)...)
	if err == nil {
		return nil
	}
	if headHash(g, ctx) != "" {
		return err
	}
	_, err = g.run(ctx, nil, append([]string{"--literal-pathspecs", "reset", "-q", "--"}, paths...)...)
	return err
}

// commit writes the message in on stdin, so nothing in it is quoted or
// escaped, and keeps it verbatim, as the interface wrote it.
func commit(g Git, ctx context.Context, message string) (string, error) {
	out, err := g.run(ctx, strings.NewReader(message), "commit", "-q", "--cleanup=verbatim", "-F", "-")
	if err != nil {
		return "", err
	}
	hash, err := head(g, ctx)
	if err != nil {
		return "", err
	}
	if hash == "" {
		return "", fmt.Errorf("提交后读不到 HEAD: %s", strings.TrimSpace(string(out)))
	}
	return hash, nil
}

// logField separates the fields of a log line, and logFormat is the
// git format that writes them; git expands %x00 itself, because an
// argument cannot hold a NUL byte.
const (
	logField  = "\x00"
	logFormat = "%H%x00%at%x00%s"
)

func logOf(g Git, ctx context.Context, n int) ([]Commit, error) {
	// git log refuses an unborn branch; with no commit there is no log.
	if headHash(g, ctx) == "" {
		return nil, nil
	}
	args := []string{"log", "--format=" + logFormat}
	if n >= 0 {
		args = append(args, "-n", strconv.Itoa(n))
	}
	args = append(args, "--")
	out, err := g.run(ctx, nil, args...)
	if err != nil {
		return nil, err
	}
	return parseLog(out)
}

func parseLog(out []byte) ([]Commit, error) {
	var commits []Commit
	for _, line := range strings.Split(string(out), "\n") {
		if line == "" {
			continue
		}
		fields := strings.SplitN(line, logField, 3)
		if len(fields) != 3 {
			return nil, fmt.Errorf("无法解析 git log 行 %q", line)
		}
		seconds, err := strconv.ParseInt(fields[1], 10, 64)
		if err != nil {
			return nil, fmt.Errorf("git log 时间 %q: %w", fields[1], err)
		}
		commits = append(commits, Commit{
			Hash:    fields[0],
			When:    time.Unix(seconds, 0),
			Subject: fields[2],
		})
	}
	return commits, nil
}

func show(g Git, ctx context.Context, hash string) (string, error) {
	out, err := g.run(ctx, nil, "show", "--no-color", "--no-ext-diff", "--format=fuller", hash, "--")
	return string(out), err
}

func discard(g Git, ctx context.Context, paths ...string) error {
	if len(paths) == 0 {
		return errors.New("未选择 Git 路径")
	}
	_, err := g.run(ctx, nil, append([]string{"--literal-pathspecs", "restore", "--"}, paths...)...)
	return err
}

// headHash is Head: an unreadable HEAD is reported as no commit.
func headHash(g Git, ctx context.Context) string {
	hash, err := head(g, ctx)
	if err != nil {
		return ""
	}
	return hash
}

func head(g Git, ctx context.Context) (string, error) {
	out, err := g.run(ctx, nil, "rev-parse", "--verify", "--quiet", "HEAD")
	if err != nil {
		return "", err
	}
	return strings.TrimSpace(string(out)), nil
}

func summary(line string) string { return strings.TrimSpace(line) }

// run runs one git command in Dir with LC_ALL=C and returns its stdout.
// Stderr goes into the error of a failed command. The environment is a
// short allowlist, so no ambient GIT_* variable points git at another
// repository or index.
func (g Git) run(ctx context.Context, stdin io.Reader, args ...string) ([]byte, error) {
	return g.runEnv(ctx, stdin, nil, args...)
}

func (g Git) runEnv(ctx context.Context, stdin io.Reader, env []string, args ...string) ([]byte, error) {
	if ctx == nil {
		ctx = context.Background()
	}
	cmd := exec.CommandContext(ctx, "git", args...)
	cmd.Dir = g.Dir
	cmd.Env = append(gitEnv(), env...)
	if stdin != nil {
		cmd.Stdin = stdin
	}
	var stdout, stderr bytes.Buffer
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		if ctxErr := ctx.Err(); ctxErr != nil {
			return nil, fmt.Errorf("git %s: %w", strings.Join(args, " "), ctxErr)
		}
		msg := strings.TrimSpace(stderr.String())
		if msg != "" {
			return stdout.Bytes(), fmt.Errorf("git %s: %w: %s", strings.Join(args, " "), err, msg)
		}
		return stdout.Bytes(), fmt.Errorf("git %s: %w", strings.Join(args, " "), err)
	}
	return stdout.Bytes(), nil
}

// gitEnv is what git inherits: enough to find the user's configuration
// and the ssh agent, nothing more.
func gitEnv() []string {
	env := make([]string, 0, 8)
	for _, key := range []string{"HOME", "XDG_CONFIG_HOME", "SSH_AUTH_SOCK", "PATH"} {
		if value, ok := os.LookupEnv(key); ok {
			env = append(env, key+"="+value)
		}
	}
	return append(env, "LC_ALL=C", "GIT_TERMINAL_PROMPT=0")
}

// historyRef 是快照链挂的引用。它在用户的分支与标签之外，git log、
// git status 与推送都看不见它；仓库里只有 git fsck 把它当可达对象。
const historyRef = "refs/guix-center/history"

// Isolate the temporary Git index and commit identity from the user.
func recordSnapshot(g Git, ctx context.Context, files []string, summary string, onlyChanges bool) (string, error) {
	dir, err := os.MkdirTemp("", "guix-center-index-*")
	if err != nil {
		return "", err
	}
	defer os.RemoveAll(dir)
	env := []string{
		"GIT_INDEX_FILE=" + filepath.Join(dir, "index"),
		"GIT_AUTHOR_NAME=Guix Center", "GIT_AUTHOR_EMAIL=guix-center@localhost",
		"GIT_COMMITTER_NAME=Guix Center", "GIT_COMMITTER_EMAIL=guix-center@localhost",
		"GIT_CONFIG_COUNT=1", "GIT_CONFIG_KEY_0=core.hooksPath", "GIT_CONFIG_VALUE_0=" + os.DevNull,
	}
	tip, err := readHistoryTip(g, ctx)
	if err != nil {
		return "", err
	}
	tree, err := snapshotTree(g, ctx, env, files)
	if err != nil {
		return "", err
	}
	if onlyChanges && tip != "" {
		old, err := historyTree(g, ctx, tip)
		if err != nil {
			return "", err
		}
		if old == tree {
			return "", nil
		}
	}
	args := []string{"commit-tree", tree}
	if tip != "" {
		args = append(args, "-p", tip)
	}
	out, err := g.runEnv(ctx, strings.NewReader(summary), env, args...)
	if err != nil {
		return "", err
	}
	hash := strings.TrimSpace(string(out))
	if _, err := g.runEnv(ctx, nil, env, "update-ref", historyRef, hash, tip); err != nil {
		return "", err
	}
	return hash, nil
}

// Feed file contents directly to Git. Working-tree attributes and clean
// filters are for user commits, while a snapshot must preserve the bytes.
func snapshotTree(g Git, ctx context.Context, env, files []string) (string, error) {
	root, err := os.OpenRoot(g.Dir)
	if err != nil {
		return "", err
	}
	defer root.Close()
	var entries bytes.Buffer
	for _, path := range files {
		info, err := root.Lstat(path)
		if os.IsNotExist(err) {
			continue
		}
		if err != nil {
			return "", err
		}
		if !info.Mode().IsRegular() {
			return "", fmt.Errorf("%s 不是普通文件", path)
		}
		f, err := root.Open(path)
		if err != nil {
			return "", err
		}
		blob, err := g.run(ctx, f, "hash-object", "-w", "--stdin")
		f.Close()
		if err != nil {
			return "", err
		}
		mode := "100644"
		if info.Mode()&0o100 != 0 {
			mode = "100755"
		}
		fmt.Fprintf(&entries, "%s %s\t%s\x00", mode, bytes.TrimSpace(blob), path)
	}
	if _, err := g.runEnv(ctx, &entries, env, "update-index", "-z", "--index-info"); err != nil {
		return "", err
	}
	out, err := g.runEnv(ctx, nil, env, "write-tree")
	return strings.TrimSpace(string(out)), err
}

func readHistoryTip(g Git, ctx context.Context) (string, error) {
	out, err := g.run(ctx, nil, "rev-parse", "--verify", "--quiet", historyRef)
	var exit *exec.ExitError
	if errors.As(err, &exit) && exit.ExitCode() == 1 {
		return "", nil
	}
	return strings.TrimSpace(string(out)), err
}

// historyTree 读一个 commit 的树 hash。
func historyTree(g Git, ctx context.Context, hash string) (string, error) {
	out, err := g.run(ctx, nil, "show", "-s", "--format=%T", hash)
	if err != nil {
		return "", err
	}
	return strings.TrimSpace(string(out)), nil
}

// historyList 是 History 的实现：沿快照链从新到旧列出 commit。
func historyList(g Git, ctx context.Context, n int) ([]Commit, error) {
	tip, err := readHistoryTip(g, ctx)
	if err != nil || tip == "" {
		return nil, err
	}
	args := []string{"log", "--format=" + logFormat}
	if n >= 0 {
		args = append(args, "-n", strconv.Itoa(n))
	}
	args = append(args, tip)
	out, err := g.run(ctx, nil, args...)
	if err != nil {
		return nil, err
	}
	return parseLog(out)
}

// historyFileList 是快照里的文件清单。
func historyFileList(g Git, ctx context.Context, hash string) ([]string, error) {
	out, err := g.run(ctx, nil, "ls-tree", "-r", "-z", hash)
	if err != nil {
		return nil, err
	}
	var files []string
	for entry := range bytes.SplitSeq(out, []byte{0}) {
		if len(entry) == 0 {
			continue
		}
		meta, path, ok := bytes.Cut(entry, []byte{'\t'})
		if !ok || !(bytes.HasPrefix(meta, []byte("100644 blob ")) || bytes.HasPrefix(meta, []byte("100755 blob "))) {
			return nil, fmt.Errorf("快照含不支持的文件类型: %s", meta)
		}
		files = append(files, string(path))
	}
	return files, nil
}

// historyFileBytes 读快照里一个文件的内容。
func historyFileBytes(g Git, ctx context.Context, hash, path string) ([]byte, error) {
	return g.run(ctx, nil, "show", hash+":"+path)
}
