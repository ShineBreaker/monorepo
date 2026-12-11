// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package exec

import (
	"bytes"
	"context"
	"crypto/rand"
	"encoding/hex"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"sort"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// Sizes and delays of a job. Tests shorten sigtermDelay.
const (
	queueSize  = 256      // lines kept for the interface when nobody reads them
	tailSize   = 50       // lines kept in Result.Tail
	maxPartial = 64 << 10 // a line longer than this is emitted in pieces
	ownerOnly  = 0o700    // logs and request files are private to the user
	logSuffix  = ".log"
)

var (
	sigtermDelay = 10 * time.Second // between SIGINT and SIGTERM to the process group
	pipeGrace    = 2 * time.Second  // wait for output pipes a grandchild keeps open after the process exits
)

// job is a running Handle: the process, its log, its queues.
type job struct {
	id      string
	title   string
	logPath string

	mu       sync.Mutex // process lifecycle
	outputMu sync.Mutex // serializes the two output streams
	log      *os.File
	tail     []string
	nextTail int              // oldest slot once the tail is full
	tap      func(Line, bool) // synchronous consumer of every line, nil for Start
	dropped  atomic.Int64

	lines        chan Line
	done         chan Result
	ended        chan struct{} // closed once the process is reaped
	endOnce      sync.Once
	reaped       bool // guarded by mu: after it, no signal is sent to the pid
	pid          int
	process      *os.Process
	waitable     bool          // group leader has exited and is reserved for reaping
	escalated    chan struct{} // numeric group signalling must finish before reaping
	groupCleanup func()        // completes cancellation against the retained group handle
	termDelay    time.Duration // read from sigtermDelay at start, so tests may change the latter
	grace        time.Duration // read from pipeGrace at start
	signals      sync.Once
	cause        error // why the job was interrupted, errs.ErrCancelled or the context's error
	waitErr      error // the *exec.ExitError of a non-zero exit
}

// Start is documented in api.go. A setup failure (no command, no log
// directory) is returned here; a process that cannot be started reports
// through Done with Result.Err, like a cancelled or failing job.
func (r *Runner) start(ctx context.Context, spec Job, tap func(Line, bool)) (*Handle, *job, error) {
	if len(spec.Argv) == 0 || spec.Argv[0] == "" {
		return nil, nil, errors.New("作业缺少命令")
	}
	dir := r.LogDir
	if dir == "" {
		var err error
		if dir, err = defaultLogDir(); err != nil {
			return nil, nil, err
		}
	}
	if err := os.MkdirAll(dir, ownerOnly); err != nil {
		return nil, nil, fmt.Errorf("日志目录 %s: %w", dir, err)
	}
	j := &job{
		title:     spec.Title,
		lines:     make(chan Line, queueSize),
		done:      make(chan Result, 1),
		ended:     make(chan struct{}),
		tap:       tap,
		termDelay: sigtermDelay,
		grace:     pipeGrace,
	}
	if err := j.openLog(dir, spec); err != nil {
		return nil, nil, err
	}
	cmd := exec.Command(spec.Argv[0], spec.Argv[1:]...)
	cmd.Dir = spec.Dir
	cmd.Env = jobEnv(spec.Env)
	cmd.Stdin = spec.Stdin
	cmd.SysProcAttr = newProcessGroup()
	out, errw := &streamWriter{stream: "out", job: j}, &streamWriter{stream: "err", job: j}
	cmd.Stdout, cmd.Stderr = out, errw
	cmd.WaitDelay = j.grace
	if err := cmd.Start(); err != nil {
		j.finish(cmd, err)
		return j.handle(), j, nil
	}
	j.mu.Lock()
	j.pid = cmd.Process.Pid
	j.process = cmd.Process
	j.mu.Unlock()
	go j.wait(ctx, cmd, out, errw)
	return j.handle(), j, nil
}

// handle is the public view of the job.
func (j *job) handle() *Handle {
	return &Handle{
		ID:     j.id,
		Title:  j.title,
		Lines:  j.lines,
		Done:   j.done,
		Cancel: func() { j.interrupt(errs.ErrCancelled) },
	}
}

// openLog creates the job's log file and writes its header.
func (j *job) openLog(dir string, spec Job) error {
	var path string
	var f *os.File
	var err error
	for try := 0; try < 8; try++ {
		j.id = newID()
		path = filepath.Join(dir, j.id+logSuffix)
		f, err = os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
		if errors.Is(err, os.ErrExist) {
			continue
		}
		break
	}
	if err != nil {
		return fmt.Errorf("日志文件 %s: %w", path, err)
	}
	j.logPath, j.log = path, f
	argv := make([]string, len(spec.Argv))
	for i, a := range spec.Argv {
		argv[i] = fmt.Sprintf("%q", a)
	}
	fmt.Fprintf(f, "# %s cwd=%s argv=%s\n", time.Now().Format(time.RFC3339), spec.Dir, strings.Join(argv, " "))
	return nil
}

// wait reaps the process and publishes the result. The context ends up
// as an interruption; output pipes still open after the exit are closed
// after pipeGrace.
func (j *job) wait(ctx context.Context, cmd *exec.Cmd, out, errw *streamWriter) {
	go func() {
		select {
		case <-ctx.Done():
			j.interrupt(ctx.Err())
		case <-j.ended:
		}
	}()
	// On Linux, reserve the group ID until late signals either have a
	// kernel group handle or have been delivered.
	if waitForGroupLeader(j.pid) {
		j.mu.Lock()
		j.waitable = true
		escalated := j.escalated
		j.mu.Unlock()
		if escalated != nil {
			<-escalated
		}
	}
	err := cmd.Wait()
	j.markEnded() // prevents further signals through the numeric PID
	if j.groupCleanup != nil {
		j.groupCleanup()
	}
	if errors.Is(err, exec.ErrWaitDelay) {
		err = nil
	}
	out.flush()
	errw.flush()
	j.finish(cmd, err)
}

// markEnded records that the process is gone and wakes what waits on
// the job; it is safe to call more than once.
func (j *job) markEnded() {
	j.endOnce.Do(func() {
		j.mu.Lock()
		j.reaped = true
		j.mu.Unlock()
		close(j.ended)
	})
}

// finish writes the trailer, sends Done and closes Lines.
func (j *job) finish(cmd *exec.Cmd, waitErr error) {
	j.markEnded()
	code, how := -1, ""
	if cmd.ProcessState != nil {
		code, how = cmd.ProcessState.ExitCode(), cmd.ProcessState.String()
	}
	res := Result{ExitCode: code, LogPath: j.logPath}

	j.mu.Lock()
	switch cause := j.cause; {
	case cause == errs.ErrCancelled:
		res.Err = fmt.Errorf("%w：%s", errs.ErrCancelled, how)
	case cause != nil:
		res.Err = fmt.Errorf("%w（%w）：%s", errs.ErrCancelled, cause, how)
	case waitErr != nil:
		var exit *exec.ExitError
		if errors.As(waitErr, &exit) {
			j.waitErr = exit // for Run; res.Err stays nil on a plain non-zero exit
		} else {
			res.Err = waitErr
		}
	}
	if res.Err != nil {
		j.log.WriteString(res.Err.Error() + "\n")
		j.remember(res.Err.Error())
	}
	fmt.Fprintf(j.log, "# exit %d %s\n", code, time.Now().Format(time.RFC3339))
	j.log.Close()
	res.Tail = slices.Concat(j.tail[j.nextTail:], j.tail[:j.nextTail])
	j.mu.Unlock()

	j.done <- res
	close(j.lines)
}

// interrupt sends SIGINT to the process group, then SIGTERM after
// termDelay if it is still alive. The first call wins; a job that ended
// is never signalled, so a reused pid cannot be hit.
func (j *job) interrupt(cause error) {
	j.signals.Do(func() {
		j.mu.Lock()
		defer j.mu.Unlock()
		if j.waitable || j.reaped || j.pid <= 0 {
			return
		}
		j.cause = cause
		interruptGroup(j.pid)
		if cleanup := scheduleGroupTermination(j.process, j.termDelay); cleanup != nil {
			j.groupCleanup = cleanup
			return
		}

		escalated := make(chan struct{})
		j.escalated = escalated
		go func() {
			defer close(escalated)
			t := time.NewTimer(j.termDelay)
			defer t.Stop()
			select {
			case <-t.C:
				j.mu.Lock()
				if !j.reaped {
					terminateGroup(j.pid)
				}
				j.mu.Unlock()
			case <-j.ended:
			}
		}()
	})
}

// emit is called by the stream writers with every complete line.
func (j *job) emit(l Line, nl bool) {
	j.outputMu.Lock()
	defer j.outputMu.Unlock()
	if j.log != nil {
		j.log.WriteString(l.Text + "\n") // the log keeps everything; a write error cannot be reported usefully
	}
	j.remember(l.Text)
	if j.tap == nil {
		j.pushLocked(l)
	} else {
		j.tap(l, nl)
	}
}

// remember keeps the last tailSize lines in a circular buffer. finish
// also calls it after both stream writers have stopped.
func (j *job) remember(line string) {
	if len(j.tail) < tailSize {
		j.tail = append(j.tail, line)
		return
	}
	j.tail[j.nextTail] = line
	j.nextTail = (j.nextTail + 1) % tailSize
}

// pushLocked queues a line for the interface, dropping the oldest ones
// while the queue is full. The caller holds outputMu.
func (j *job) pushLocked(l Line) {
	for {
		select {
		case j.lines <- l:
			return
		default:
		}
		select {
		case <-j.lines:
			j.dropped.Add(1)
		default:
			// a reader drained the queue in the meantime: push again
		}
	}
}

// streamWriter is a job's stdout or stderr. It cuts the stream into
// lines on "\n" and emits a line that has not ended when the stream
// closes. Bytes pass through a terminal line model first (termCleaner)
// so that carriage returns, backspaces and ANSI escapes mean what they
// mean on a terminal: guix's progress updates overwrite their line
// instead of littering it with \x1b[K fragments.
type streamWriter struct {
	stream  string
	job     *job
	cleaner TermCleaner
}

func (w *streamWriter) Write(p []byte) (int, error) {
	n := len(p)
	for len(p) > 0 {
		i := bytes.IndexByte(p, '\n')
		if i < 0 {
			w.cleaner.Write(p)
			if len(w.cleaner.line) >= maxPartial {
				w.emit(false)
			}
			break
		}
		w.cleaner.Write(p[:i])
		p = p[i+1:]
		w.emit(true)
	}
	return n, nil
}

func (w *streamWriter) emit(nl bool) {
	w.job.emit(Line{Stream: w.stream, Text: w.cleaner.Finish(), Time: time.Now()}, nl)
}

func (w *streamWriter) flush() {
	if len(w.cleaner.line) > 0 {
		w.emit(false)
	}
}

// TermCleaner plays a terminal's line editing over one output line:
// \r returns to the line start, \b steps one byte back, and bytes
// written over the line replace what was there. ANSI escape sequences
// are read whole: erasing ones (CSI K, J, H) truncate the line, cursor
// ones (CSI C, D, G) move the cursor, and the rest are dropped. A
// sequence cut across writes is completed before it acts, never half
// interpreted. UTF-8 text passes byte for byte: cursor moves are byte
// granular, which is exact for ASCII and harmless elsewhere.
type TermCleaner struct {
	line []byte // the line as a terminal would show it
	cur  int    // the cursor, a byte offset into line
	esc  []byte // an escape sequence still incomplete
}

// write feeds a chunk of output and returns nothing; the visible line
// is finished by finish when the line ends.
func (t *TermCleaner) Write(p []byte) {
	for len(p) > 0 {
		if len(t.esc) > 0 {
			t.esc = append(t.esc, p[0])
			p = p[1:]
			if termEscapeComplete(t.esc) {
				t.act(t.esc)
				t.esc = t.esc[:0]
			}
			continue
		}
		switch p[0] {
		case 0x1b:
			t.esc = append(t.esc[:0], p[0])
			p = p[1:]
		case '\r':
			t.cur = 0
			p = p[1:]
		case '\b':
			if t.cur > 0 {
				t.cur--
			}
			p = p[1:]
		case '\a', '\v', '\f', 0x00:
			// Bells, vertical moves and NULs mean nothing on a line.
			p = p[1:]
		default:
			t.put(p[0])
			p = p[1:]
		}
	}
}

// put writes one byte at the cursor, overwriting what is there.
func (t *TermCleaner) put(b byte) {
	if t.cur == len(t.line) {
		t.line = append(t.line, b)
	} else {
		t.line[t.cur] = b
	}
	t.cur++
}

// act applies the escape sequence of esc, CSI for cursor movement and
// erasing; everything else only stops being output.
func (t *TermCleaner) act(esc []byte) {
	if len(esc) < 3 || esc[1] != '[' {
		return
	}
	body := esc[2:]
	final := body[len(body)-1]
	n := 1
	if d := string(body[:len(body)-1]); d != "" {
		if v, err := strconv.Atoi(d); err == nil && v > 0 {
			n = v
		}
	}
	switch final {
	case 'K': // erase to the end of the line
		t.line = t.line[:t.cur]
	case 'J', 'H': // erase the display or home the cursor: the line goes
		t.line, t.cur = t.line[:0], 0
	case 'C': // forward
		t.cur = min(t.cur+n, len(t.line))
	case 'D': // back
		t.cur = max(t.cur-n, 0)
	case 'G': // to column n, 1-based
		t.cur = min(n-1, len(t.line))
	}
}

// finish ends the line: the partial escape of a stream that stops in
// the middle of one is dropped with it, and the trailing space runs an
// overwritten line leaves behind are cut.
// Text returns the line as a terminal shows it now, without committing
// it: live output that overwrites itself is mirrored from this.
func (t *TermCleaner) Text() string {
	return strings.TrimRight(string(t.line), " \t")
}

func (t *TermCleaner) Finish() string {
	t.esc = t.esc[:0]
	s := strings.TrimRight(string(t.line), " \t")
	t.line, t.cur = t.line[:0], 0
	return s
}

// termEscapeComplete reports whether esc is a whole escape sequence:
// CSI ends in a byte of @ through ~, OSC in BEL or ESC \, two-byte
// sequences after their second byte.
func termEscapeComplete(esc []byte) bool {
	if len(esc) < 2 {
		return false
	}
	switch esc[1] {
	case '[':
		return len(esc) >= 3 && esc[len(esc)-1] >= 0x40 && esc[len(esc)-1] <= 0x7e
	case ']':
		if esc[len(esc)-1] == '\a' {
			return true
		}
		return len(esc) >= 2 && esc[len(esc)-2] == 0x1b && esc[len(esc)-1] == '\\'
	default:
		return true
	}
}

// run is Run.
func (r *Runner) run(ctx context.Context, spec Job) ([]byte, Result, error) {
	return r.runTap(ctx, spec, nil)
}

// runTap is RunTap. The output is the standard output only; the standard
// error is in the log and the tail. The error returned is the setup
// failure, Result.Err, or the *exec.ExitError of a non-zero exit.
func (r *Runner) runTap(ctx context.Context, spec Job, consume func(Line)) ([]byte, Result, error) {
	var out bytes.Buffer
	h, j, err := r.start(ctx, spec, func(l Line, nl bool) {
		if consume != nil {
			consume(l)
		}
		if l.Stream != "out" {
			return
		}
		out.WriteString(l.Text)
		if nl {
			out.WriteByte('\n')
		}
	})
	if err != nil {
		return nil, Result{}, err
	}
	res := <-h.Done
	if res.Err != nil {
		return out.Bytes(), res, res.Err
	}
	j.mu.Lock()
	defer j.mu.Unlock()
	if res.ExitCode != 0 && j.waitErr != nil {
		return out.Bytes(), res, j.waitErr
	}
	return out.Bytes(), res, nil
}

// history is History.
func (r *Runner) history() ([]string, error) {
	dir := r.LogDir
	if dir == "" {
		var err error
		if dir, err = defaultLogDir(); err != nil {
			return nil, err
		}
	}
	entries, err := os.ReadDir(dir)
	if errors.Is(err, fs.ErrNotExist) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	type logFile struct {
		path     string
		name     string
		modified time.Time
	}
	var logs []logFile
	for _, e := range entries {
		if e.IsDir() || !strings.HasSuffix(e.Name(), logSuffix) {
			continue
		}
		info, err := e.Info()
		if err != nil {
			continue // removed between ReadDir and Info
		}
		logs = append(logs, logFile{filepath.Join(dir, e.Name()), e.Name(), info.ModTime()})
	}
	// 同一毫秒内跑完的几个作业 mtime 可能一样，用文件名里的时间戳打平：
	// 名字是 <日期>-<时刻>.<毫秒>-<哈希>.log，字典序就是先后。
	sort.Slice(logs, func(a, b int) bool {
		if !logs[a].modified.Equal(logs[b].modified) {
			return logs[a].modified.After(logs[b].modified)
		}
		return logs[a].name > logs[b].name
	})
	paths := make([]string, len(logs))
	for i, l := range logs {
		paths[i] = l.path
	}
	return paths, nil
}

// defaultLogDir is ~/.cache/guix-center/jobs.
func defaultLogDir() (string, error) {
	base, err := os.UserCacheDir()
	if err != nil {
		return "", err
	}
	return filepath.Join(base, "guix-center", "jobs"), nil
}

// newID is a time-ordered job id with a random suffix, so that logs sort
// by age and never collide.
func newID() string {
	var b [4]byte
	rand.Read(b[:])
	return time.Now().Format("20060102-150405.000") + "-" + hex.EncodeToString(b[:])
}

// keptEnv are the variables of the parent's environment that a job
// keeps; everything else is dropped so a job does not depend on the
// session that started it. PATH and HOME locate guix and git, SHELL is
// checked by pkexec against /etc/shells, the certificate variables let
// guix pull, SSH_AUTH_SOCK lets git reach a remote. GNUPGHOME is what
// lets a signed commit find its secret key: it defaults to ~/.gnupg,
// which carries no key material on systems that moved the home. The
// display variables let gpg-agent's pinentry pop its passphrase dialog
// on the user's session, QT_QPA_PLATFORM=wayland makes that dialog a
// native Wayland window, which the compositor raises focused on the
// current workspace instead of an XWayland one landing anywhere;
// GPG_TTY is deliberately absent, because the job has no terminal and
// a curses fallback would die on /dev/null.
var keptEnv = []string{
	"PATH", "HOME", "USER", "LOGNAME", "SHELL", "TMPDIR",
	"XDG_RUNTIME_DIR", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME",
	"GUIX_LOCPATH", "SSL_CERT_FILE", "SSL_CERT_DIR", "SSH_AUTH_SOCK",
	"GNUPGHOME", "WAYLAND_DISPLAY", "DISPLAY", "QT_QPA_PLATFORM",
}

// jobEnv is the minimal environment, the job's additions and LC_ALL=C,
// which nothing overrides so output stays parseable.
func jobEnv(extra []string) []string {
	env := make([]string, 0, len(keptEnv)+len(extra)+1)
	for _, k := range keptEnv {
		if v, ok := os.LookupEnv(k); ok {
			env = append(env, k+"="+v)
		}
	}
	for _, kv := range extra {
		if strings.HasPrefix(kv, "LC_ALL=") {
			continue
		}
		env = append(env, kv)
	}
	return append(env, "LC_ALL=C")
}
