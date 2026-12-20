// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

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

// initRepo is Init.
func initRepo(g Git, ctx context.Context) error {
	_, err := g.run(ctx, nil, "init")
	return err
}

func status(g Git, ctx context.Context) (string, []GitStatusEntry, error) {
	out, err := g.run(ctx, nil, "status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all")
	if err != nil {
		return "", nil, err
	}
	branch, entries, err := parseStatus(out)
	if err != nil {
		return "", nil, err
	}
	if err := numstatInto(g, ctx, entries); err != nil {
		return "", nil, err
	}
	return branch, entries, nil
}

// numstatInto fills the line counts of the entries from the two numstat
// diffs of the index and the working tree. Renames count as a deletion
// and an addition: --no-renames keeps the path a plain field, one side
// of the rename unnamed, so no record needs two paths.
func numstatInto(g Git, ctx context.Context, entries []GitStatusEntry) error {
	byPath := make(map[string]*GitStatusEntry, len(entries))
	for i := range entries {
		byPath[entries[i].Path] = &entries[i]
	}
	read := func(cached bool, assign func(entry *GitStatusEntry, adds, dels int)) error {
		args := []string{"diff", "--numstat", "--no-renames", "-z"}
		if cached {
			args = append(args, "--cached")
		}
		out, err := g.run(ctx, nil, args...)
		if err != nil {
			return err
		}
		return parseNumstat(out, func(path string, adds, dels int) {
			if entry, ok := byPath[path]; ok {
				assign(entry, adds, dels)
			}
		})
	}
	if err := read(true, func(entry *GitStatusEntry, adds, dels int) {
		entry.StagedAdds, entry.StagedDels = adds, dels
	}); err != nil {
		return err
	}
	return read(false, func(entry *GitStatusEntry, adds, dels int) {
		entry.WtAdds, entry.WtDels = adds, dels
	})
}

// parseNumstat reads numstat records as -z writes them: a "+\t-\t" pair
// of counts, a tab, then the path up to the NUL. Binary files count as
// -1, as the diff writes "-" for them.
func parseNumstat(out []byte, each func(path string, adds, dels int)) error {
	for len(out) > 0 {
		end := bytes.IndexByte(out, 0)
		if end < 0 {
			return fmt.Errorf("git diff --numstat 缺少路径结束: %q", out)
		}
		record := string(out[:end])
		out = out[end+1:]
		if record == "" {
			continue
		}
		fields := strings.SplitN(record, "\t", 3)
		if len(fields) != 3 {
			return fmt.Errorf("无法解析 git diff --numstat 记录 %q", record)
		}
		count := func(s string) (int, error) {
			if s == "-" {
				return -1, nil
			}
			n, err := strconv.Atoi(s)
			if err != nil {
				return 0, fmt.Errorf("git diff --numstat 计数 %q: %w", s, err)
			}
			return n, nil
		}
		adds, err := count(fields[0])
		if err != nil {
			return err
		}
		dels, err := count(fields[1])
		if err != nil {
			return err
		}
		each(fields[2], adds, dels)
	}
	return nil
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
	entry.HeadMissing = xy[0] == 'A'
	entry.IndexMissing = xy[1] == 'A'
	entry.StagedAdds, entry.StagedDels = -1, -1
	entry.WtAdds, entry.WtDels = -1, -1
	return entry
}

// changeTexts reads the two sides of one change as the diff viewer
// compares them: HEAD against the index for a staged change, the index
// against the working tree otherwise. A staged untracked entry is the
// index against the working tree too, as nothing of it is in HEAD. A
// side missing on disk or in the object database comes out empty, so
// the viewer shows it as a whole-file addition or deletion.
func changeTexts(g Git, ctx context.Context, entry GitStatusEntry, staged bool) (Comparison, error) {
	oldName, newName := entry.Path, entry.Path
	if staged && entry.IndexFrom != "" {
		oldName = entry.IndexFrom
	}
	var oldText, newText string
	worktree := func(path string) (string, error) {
		data, err := os.ReadFile(filepath.Join(g.Dir, filepath.FromSlash(path)))
		if err != nil {
			if os.IsNotExist(err) {
				return "", nil
			}
			return "", err
		}
		return string(data), nil
	}
	blob := func(spec string) (string, error) {
		data, err := showBlob(g, ctx, spec)
		if errors.Is(err, errNoBlob) {
			return "", nil
		}
		if err != nil {
			return "", err
		}
		return string(data), nil
	}
	var err error
	switch {
	case entry.Untracked:
		if newText, err = worktree(entry.Path); err != nil {
			return Comparison{}, err
		}
	case staged:
		if !entry.HeadMissing {
			if oldText, err = blob("HEAD:" + oldName); err != nil {
				return Comparison{}, err
			}
		}
		if newText, err = blob(":" + entry.Path); err != nil {
			return Comparison{}, err
		}
	default:
		if !entry.IndexMissing {
			if oldText, err = blob(":" + entry.Path); err != nil {
				return Comparison{}, err
			}
		}
		if newText, err = worktree(entry.Path); err != nil {
			return Comparison{}, err
		}
	}
	return Comparison{Old: FileText{Path: oldName, Text: oldText}, New: FileText{Path: newName, Text: newText}}, nil
}

// errNoBlob is the sentinel for a path missing from the object the
// side logic read; the caller treats it as an empty side.
var errNoBlob = errors.New("对象不存在")

// showBlob reads one object, reporting errNoBlob for the paths a
// change does not have on that side. The message shapes are git's
// LC_ALL=C wording, with the path left out of the match.
func showBlob(g Git, ctx context.Context, spec string) ([]byte, error) {
	out, err := g.run(ctx, nil, "show", spec)
	if err != nil {
		msg := err.Error()
		if strings.Contains(msg, "does not exist") || strings.Contains(msg, "exists on disk, but not in") || strings.Contains(msg, "unknown revision") {
			return nil, errNoBlob
		}
		return nil, err
	}
	return out, nil
}

// stageAll stages every tracked change and every untracked file.
func stageAll(g Git, ctx context.Context) error {
	_, err := g.run(ctx, nil, "add", "-A")
	return err
}

// unstageAll moves the whole index back to HEAD. git reset without
// paths does exactly that, and on an unborn branch it empties the
// index, which is the same thing without a parent.
func unstageAll(g Git, ctx context.Context) error {
	_, err := g.run(ctx, nil, "reset", "-q")
	return err
}

// stashPush shelves the working tree and index, as git stash push does;
// untracked files are included, as the interface sells it as a full
// shelf of the workspace.
func stashPush(g Git, ctx context.Context) error {
	_, err := g.run(ctx, nil, "stash", "push", "-q", "--include-untracked")
	return err
}

// stashPop applies the newest entry of the stash and drops it on
// success, as git stash pop does; a conflict leaves the entry in the
// list, which is git's own behavior the interface surfaces as an error.
func stashPop(g Git, ctx context.Context) error {
	_, err := g.run(ctx, nil, "stash", "pop", "-q")
	return err
}

// stashCount reports how many entries the stash list holds.
func stashCount(g Git, ctx context.Context) (int, error) {
	// rev-parse --quiet exits 1 without the ref; that is an empty stash,
	// not a failure.
	out, err := g.run(ctx, nil, "rev-parse", "--verify", "--quiet", "refs/stash")
	var exit *exec.ExitError
	if errors.As(err, &exit) && exit.ExitCode() == 1 {
		return 0, nil
	}
	if err != nil {
		return 0, err
	}
	if strings.TrimSpace(string(out)) == "" {
		return 0, nil
	}
	// 入口数是 reflog 的行数；rev-list 会把 stash 的多个父提交算进来。
	list, err := g.run(ctx, nil, "reflog", "show", "--format=%H", "refs/stash")
	if err != nil {
		return 0, err
	}
	n := 0
	for _, line := range strings.Split(strings.TrimSpace(string(list)), "\n") {
		if line != "" {
			n++
		}
	}
	return n, nil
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
	return commitWith(g, ctx, message, []string{"commit", "-q", "--cleanup=verbatim", "-F", "-"})
}

// commitPaths commits the working tree contents of paths alone. --only
// is what makes git disregard the rest of the index; the paths follow a
// "--" so that none of them is read as an option.
func commitPaths(g Git, ctx context.Context, paths []string, message string, sign bool) (string, error) {
	if len(paths) == 0 {
		return "", errors.New("未选择 Git 路径")
	}
	// 未被跟踪的路径（首次写入的 channel.lock）先进索引：commit
	// --only 只认索引里有的路径，不先 add 就直接报 pathspec 不匹配。
	add := append([]string{"--literal-pathspecs", "add", "--"}, paths...)
	if _, err := g.run(ctx, nil, add...); err != nil {
		return "", err
	}
	args := []string{"--literal-pathspecs", "commit", "-q", "--cleanup=verbatim", "-F", "-", "--only"}
	if sign {
		args = append(args, "-S")
	} else {
		args = append(args, "--no-gpg-sign")
	}
	return commitWith(g, ctx, message, append(append(args, "--"), paths...))
}

func commitWith(g Git, ctx context.Context, message string, args []string) (string, error) {
	out, err := g.run(ctx, strings.NewReader(message), args...)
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

// commitState refuses a commit that would land nowhere or in the middle
// of another operation: a commit during a rebase, merge, cherry-pick or
// revert belongs to that operation, not to a command of this program
// (a rebase detaches HEAD, so the operation is named first); a detached
// HEAD otherwise has no branch to commit onto.
func commitState(g Git, ctx context.Context) error {
	for _, state := range []string{"rebase-merge", "rebase-apply", "MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD"} {
		out, err := g.run(ctx, nil, "rev-parse", "--git-path", state)
		if err != nil {
			return err
		}
		path := strings.TrimSpace(string(out))
		if path != "" && !filepath.IsAbs(path) {
			path = filepath.Join(g.Dir, path)
		}
		if _, err := os.Stat(path); err == nil {
			return fmt.Errorf("Git 操作进行中（%s），不提交", state)
		}
	}
	if _, err := g.run(ctx, nil, "symbolic-ref", "-q", "--short", "HEAD"); err != nil {
		return errors.New("HEAD 没有指向分支（detached HEAD），不提交")
	}
	return nil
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
// gitEnv 是每条 git 命令的启动环境。白名单与 exec 包的 jobEnv 同一
// 口径：GNUPGHOME 让签名提交找得到私钥（默认 ~/.gnupg 在迁移过的系统
// 上是空的），DISPLAY/WAYLAND_DISPLAY 让 gpg-agent 的 pinentry 能在
// 用户会话里弹密码框；GPG_TTY 不在列，作业没有终端，curses 兜底会
// 死在 /dev/null 上。
func gitEnv() []string {
	env := make([]string, 0, 12)
	for _, key := range []string{"HOME", "XDG_CONFIG_HOME", "XDG_RUNTIME_DIR", "SSH_AUTH_SOCK", "PATH", "GNUPGHOME", "WAYLAND_DISPLAY", "DISPLAY", "QT_QPA_PLATFORM"} {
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
