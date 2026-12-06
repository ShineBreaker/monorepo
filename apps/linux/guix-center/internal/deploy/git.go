// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package deploy

import (
	"bytes"
	"context"
	"fmt"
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
	renamed := false
	for _, record := range strings.Split(string(out), "\x00") {
		if renamed {
			renamed = false
			continue
		}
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
			if len(fields) != 9 {
				return "", nil, fmt.Errorf("无法解析 git status 记录 %q", record)
			}
			entries = append(entries, statusEntry(fields[1], fields[8]))
		case '2':
			fields := strings.SplitN(record, " ", 10)
			if len(fields) != 10 {
				return "", nil, fmt.Errorf("无法解析 git status 记录 %q", record)
			}
			entries = append(entries, statusEntry(fields[1], fields[9]))
			renamed = true
		case 'u':
			fields := strings.SplitN(record, " ", 11)
			if len(fields) != 11 {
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

func gitDiff(g Git, ctx context.Context, path string, staged bool) (string, error) {
	args := []string{"diff", "--no-color", "--no-ext-diff"}
	if staged {
		args = append(args, "--cached")
	}
	if path != "" {
		args = append(args, "--", path)
	}
	out, err := g.run(ctx, nil, args...)
	return string(out), err
}

func stage(g Git, ctx context.Context, paths ...string) error {
	_, err := g.run(ctx, nil, append([]string{"add", "--"}, paths...)...)
	return err
}

// unstage restores the index entry from HEAD. Before the first commit
// there is no HEAD to restore from; reset then drops the entries alone,
// which is the same thing for an index without a parent.
func unstage(g Git, ctx context.Context, paths ...string) error {
	_, err := g.run(ctx, nil, append([]string{"restore", "--staged", "--"}, paths...)...)
	if err == nil {
		return nil
	}
	if headHash(g, ctx) != "" {
		return err
	}
	_, err = g.run(ctx, nil, append([]string{"reset", "-q", "--"}, paths...)...)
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
	_, err := g.run(ctx, nil, append([]string{"restore", "--"}, paths...)...)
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
func (g Git) run(ctx context.Context, stdin *strings.Reader, args ...string) ([]byte, error) {
	if ctx == nil {
		ctx = context.Background()
	}
	cmd := exec.CommandContext(ctx, "git", args...)
	cmd.Dir = g.Dir
	cmd.Env = append(gitEnv(), "LC_ALL=C", "GIT_TERMINAL_PROMPT=0")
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
			return nil, fmt.Errorf("git %s: %w: %s", strings.Join(args, " "), err, msg)
		}
		return nil, fmt.Errorf("git %s: %w", strings.Join(args, " "), err)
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
	return env
}

// historyRef 是快照链挂的引用。它在用户的分支与标签之外，git log、
// git status 与推送都看不见它；仓库里只有 git fsck 把它当可达对象。
const historyRef = "refs/guix-center/history"

// snapshotEnv 在 gitEnv 上补快照提交的身份。机器快照不属于用户，
// 用工具自身的名义，免得用户的提交统计里混入机器条目。
func snapshotEnv() []string {
	return append(gitEnv(),
		"LC_ALL=C", "GIT_TERMINAL_PROMPT=0",
		"GIT_AUTHOR_NAME=Guix Center",
		"GIT_AUTHOR_EMAIL=guix-center@localhost",
		"GIT_COMMITTER_NAME=Guix Center",
		"GIT_COMMITTER_EMAIL=guix-center@localhost",
	)
}

// runIndex 在隔离的临时索引上跑一条 git 命令：快照机制全程不碰用户的
// 索引、HEAD 与工作区以外的任何状态。env 必须含 GIT_INDEX_FILE。
func (g Git) runIndex(ctx context.Context, indexPath string, stdin *strings.Reader, args ...string) ([]byte, error) {
	if ctx == nil {
		ctx = context.Background()
	}
	cmd := exec.CommandContext(ctx, "git", args...)
	cmd.Dir = g.Dir
	cmd.Env = append(snapshotEnv(), "GIT_INDEX_FILE="+indexPath)
	if stdin != nil {
		cmd.Stdin = stdin
	}
	var stdout, stderr bytes.Buffer
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		msg := strings.TrimSpace(stderr.String())
		if msg != "" {
			return nil, fmt.Errorf("git %s: %w: %s", strings.Join(args, " "), err, msg)
		}
		return nil, fmt.Errorf("git %s: %w", strings.Join(args, " "), err)
	}
	return stdout.Bytes(), nil
}

// snapshotTree 把 files 的当前工作区字节装进一棵树：在临时索引上
// update-index --add 逐文件写入再 write-tree。文件不存在时跳过（删除
// 的文件不进快照，恢复语义由此而来）。返回树 hash 与实际收录的文件。
func snapshotTree(g Git, ctx context.Context, indexPath string, files []string) (string, error) {
	if _, err := g.runIndex(ctx, indexPath, nil, "read-tree", "--empty"); err != nil {
		return "", err
	}
	for _, file := range files {
		if _, err := os.Stat(filepath.Join(g.Dir, filepath.FromSlash(file))); err != nil {
			continue
		}
		if _, err := g.runIndex(ctx, indexPath, nil, "update-index", "-q", "--add", "--", file); err != nil {
			return "", err
		}
	}
	out, err := g.runIndex(ctx, indexPath, nil, "write-tree")
	if err != nil {
		return "", err
	}
	return strings.TrimSpace(string(out)), nil
}

// snapshotFiles 是 Snapshot 的实现：把 files 的工作区状态快照成一个
// commit 挂在 historyRef 链上，返回新 commit 的 hash。files 为空或全部
// 不存在时返回空串——没有内容就没有快照。
func snapshotFiles(g Git, ctx context.Context, files []string, summary string) (string, error) {
	index, err := os.CreateTemp("", "guix-center-index-*")
	if err != nil {
		return "", err
	}
	indexPath := index.Name()
	index.Close()
	defer os.Remove(indexPath)

	tree, err := snapshotTree(g, ctx, indexPath, files)
	if err != nil {
		return "", err
	}
	args := []string{"commit-tree", tree}
	if tip := historyTip(g, ctx); tip != "" {
		args = append(args, "-p", tip)
	}
	out, err := g.runIndex(ctx, indexPath, strings.NewReader(summary), args...)
	if err != nil {
		return "", err
	}
	hash := strings.TrimSpace(string(out))
	if hash == "" {
		return "", fmt.Errorf("commit-tree 没有输出 hash")
	}
	if _, err := g.run(ctx, nil, "update-ref", historyRef, hash); err != nil {
		return "", err
	}
	return hash, nil
}

// ensureBaseline 在写入前保底：工作区的当前状态与快照链顶端不一致
// 时，先把当前状态作为一个快照补进链里。首个编辑之前链是空的，基线
// 就是仓库的最初状态；之后不一致说明有人绕过程序改了文件，基线把
// 那份外部改动留住，undo 才能跨过它走回任意一个点。返回补进的快照
// hash；状态一致、无需基线时返回空串。
func ensureBaseline(g Git, ctx context.Context, files []string, summary string) (string, error) {
	index, err := os.CreateTemp("", "guix-center-index-*")
	if err != nil {
		return "", err
	}
	indexPath := index.Name()
	index.Close()
	defer os.Remove(indexPath)

	tree, err := snapshotTree(g, ctx, indexPath, files)
	if err != nil {
		return "", err
	}
	tip := historyTip(g, ctx)
	if tip != "" {
		tipTree, err := historyTree(g, ctx, tip)
		if err != nil {
			return "", err
		}
		if tipTree == tree {
			return "", nil
		}
	}
	args := []string{"commit-tree", tree}
	if tip != "" {
		args = append(args, "-p", tip)
	}
	out, err := g.runIndex(ctx, indexPath, strings.NewReader(summary), args...)
	if err != nil {
		return "", err
	}
	hash := strings.TrimSpace(string(out))
	if hash == "" {
		return "", fmt.Errorf("commit-tree 没有输出 hash")
	}
	if _, err := g.run(ctx, nil, "update-ref", historyRef, hash); err != nil {
		return "", err
	}
	return hash, nil
}

// historyTip 是快照链的当前顶端；从未快照过时为空。
func historyTip(g Git, ctx context.Context) string {
	out, err := g.run(ctx, nil, "rev-parse", "--verify", "--quiet", historyRef)
	if err != nil {
		return ""
	}
	return strings.TrimSpace(string(out))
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
	if historyTip(g, ctx) == "" {
		return nil, nil
	}
	args := []string{"log", "--format=" + logFormat}
	if n >= 0 {
		args = append(args, "-n", strconv.Itoa(n))
	}
	args = append(args, historyRef)
	out, err := g.run(ctx, nil, args...)
	if err != nil {
		return nil, err
	}
	return parseLog(out)
}

// historyFileList 是快照里的文件清单。
func historyFileList(g Git, ctx context.Context, hash string) ([]string, error) {
	out, err := g.run(ctx, nil, "ls-tree", "-r", "--name-only", hash)
	if err != nil {
		return nil, err
	}
	var files []string
	for _, line := range strings.Split(strings.TrimSpace(string(out)), "\n") {
		if line != "" {
			files = append(files, line)
		}
	}
	return files, nil
}

// historyFileBytes 读快照里一个文件的内容。
func historyFileBytes(g Git, ctx context.Context, hash, path string) ([]byte, error) {
	return g.run(ctx, nil, "show", hash+":"+path)
}
