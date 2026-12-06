// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package priv

import (
	"context"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	osexec "os/exec"
	"path/filepath"
	"strconv"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/exec"
)

const (
	helperName    = "guix-center-helper"
	helperRun     = "run"      // the helper's only subcommand
	viaPolkit     = "polkit"   // Result.Via
	viaPassword   = "password" // Result.Via
	passwordTries = 3
	ownerOnly     = 0o700 // the request directory and files are private to the user
)

// helperPath is Helper: the helper beside the running executable, with
// symbolic links resolved so that a profile's symlink leads to the store
// item's bin directory.
func helperPath() string {
	exe, err := os.Executable()
	if err != nil {
		return ""
	}
	if real, err := filepath.EvalSymlinks(exe); err == nil {
		exe = real
	}
	helper := filepath.Join(filepath.Dir(exe), helperName)
	if real, err := filepath.EvalSymlinks(helper); err == nil {
		return real
	}
	return helper
}

// run is Run. Nothing is asked for before the request passed the
// whitelist and the helper was found.
func (c *Client) run(ctx context.Context, req Request, out io.Writer) (Result, error) {
	if err := req.Validate(); err != nil {
		return Result{}, err
	}
	helper := c.HelperPath
	if helper == "" {
		helper = helperPath()
	}
	if st, err := os.Stat(helper); err != nil || !st.Mode().IsRegular() {
		return Result{}, fmt.Errorf("找不到特权助手 %s", helper)
	}
	file, err := writeRequest(req)
	if err != nil {
		return Result{}, err
	}
	defer os.Remove(file)
	if out == nil {
		out = io.Discard
	}
	sudo := c.SudoPath
	if sudo == "" {
		sudo = "sudo"
	}
	if c.Mode == Password {
		return c.password(ctx, req.Argv, helper, file, sudo, out, "提权方式设置为仅密码框")
	}
	res, err := c.polkit(ctx, req.Argv, helper, file, out)
	if err == nil || !errors.Is(err, errs.ErrNoAuthAgent) {
		return res, err
	}
	if c.Mode == Polkit || c.Ask == nil {
		return res, err
	}
	reason := "polkit 不可用"
	var failure *polkitFailure
	if errors.As(err, &failure) {
		reason = "polkit 不可用：" + failure.reason
	}
	return c.password(ctx, req.Argv, helper, file, sudo, out, reason)
}

// polkit runs the helper through pkexec and reads pkexec's own failures
// off its stderr: a dismissed dialog is final, polkit being unusable is
// an error that errors.Is matches to ErrNoAuthAgent so run may fall
// back to the password dialog. pkexec runs with --disable-internal-agent
// so that a session without an authentication agent reports itself
// instead of prompting on a terminal the interface does not have.
func (c *Client) polkit(ctx context.Context, argv []string, helper, file string, out io.Writer) (Result, error) {
	res := Result{Via: viaPolkit, ExitCode: -1}
	pkexec, err := osexec.LookPath(pkexecName)
	if err != nil {
		e := &polkitFailure{reason: "找不到 pkexec"}
		res.Err = e
		return res, e
	}
	r, err := stream(ctx, out, exec.Job{
		Title: "pkexec " + filepath.Base(argv[0]),
		Argv:  []string{pkexec, "--disable-internal-agent", helper, helperRun, file},
	})
	if err != nil {
		res.Err = err
		return res, err
	}
	if r.err != nil {
		res.Err = r.err
		return res, r.err
	}
	res.ExitCode = r.code
	if r.code == 0 {
		return res, nil
	}
	kind, reason := classifyPkexec(r.code, strings.Join(r.stderr, "\n"))
	switch kind {
	case pkDenied:
		e := fmt.Errorf("%w: %s", errs.ErrElevationDenied, reason)
		res.Err = e
		return res, e
	case pkUnusable:
		e := &polkitFailure{reason: reason}
		res.Err = e
		return res, e
	}
	return res, fmt.Errorf("%s 以退出码 %d 结束", helperName, r.code)
}

// password runs the helper through sudo. A sudo credential that is
// still valid runs it without a dialog; otherwise the dialog is shown
// and the password goes to sudo's standard input, up to passwordTries
// times.
func (c *Client) password(ctx context.Context, argv []string, helper, file, sudo string, out io.Writer, reason string) (Result, error) {
	res := Result{Via: viaPassword, ExitCode: -1}
	denied := func(text string) (Result, error) {
		e := fmt.Errorf("%w: %s", errs.ErrElevationDenied, text)
		res.Err = e
		return res, e
	}
	for given := 0; ; given++ {
		job := exec.Job{
			Title: "sudo " + filepath.Base(argv[0]),
			Argv:  []string{sudo, "-n", "-p", "", "--", helper, helperRun, file},
		}
		if given > 0 { // the probe asked for a password or refused one
			if c.Ask == nil {
				return denied("需要密码但没有密码框")
			}
			pw, err := c.Ask(ctx, Prompt{Argv: argv, Reason: reason})
			if err != nil {
				res.Err = err
				return res, err
			}
			if pw == "" {
				return denied("密码框已取消")
			}
			job.Argv = []string{sudo, "-S", "-p", "", "--", helper, helperRun, file}
			job.Stdin = newSecret(pw)
		}
		r, err := stream(ctx, out, job)
		if secret, ok := job.Stdin.(*secret); ok {
			secret.wipe()
		}
		if err != nil {
			res.Err = err
			return res, err
		}
		if r.err != nil {
			res.Err = r.err
			return res, r.err
		}
		res.ExitCode = r.code
		if r.code == 0 {
			return res, nil
		}
		kind, text := classifySudo(r.code, strings.Join(r.stderr, "\n"))
		switch kind {
		case sudoNeedsPassword:
			if given > 0 {
				return denied(text)
			}
		case sudoWrongPassword:
			if given >= passwordTries {
				return denied("三次密码错误")
			}
		case sudoDenied:
			return denied(text)
		default:
			return res, fmt.Errorf("sudo: %s", text)
		}
	}
}

// stream is one job whose lines go to out; it returns the exit code,
// the stderr lines and the runner's error (cancellation, start failure).
type streamResult struct {
	code   int
	stderr []string
	err    error
}

func stream(ctx context.Context, out io.Writer, job exec.Job) (*streamResult, error) {
	h, err := (&exec.Runner{}).Start(ctx, job)
	if err != nil {
		return nil, err
	}
	r := &streamResult{code: -1}
	for l := range h.Lines {
		fmt.Fprintln(out, l.Text)
		if l.Stream == "err" {
			r.stderr = append(r.stderr, l.Text)
		}
	}
	res := <-h.Done
	r.code, r.err = res.ExitCode, res.Err
	return r, nil
}

// writeRequest writes the request as JSON into a private file of the
// user's runtime directory and returns its path.
func writeRequest(req Request) (string, error) {
	data, err := json.Marshal(req)
	if err != nil {
		return "", err
	}
	dir, err := requestDir()
	if err != nil {
		return "", err
	}
	for try := 0; try < 8; try++ {
		var b [8]byte
		rand.Read(b[:])
		path := filepath.Join(dir, hex.EncodeToString(b[:])+".json")
		f, err := os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
		if errors.Is(err, os.ErrExist) {
			continue
		}
		if err != nil {
			return "", err
		}
		_, err = f.Write(append(data, '\n'))
		if closeErr := f.Close(); err == nil {
			err = closeErr
		}
		if err != nil {
			os.Remove(path)
			return "", err
		}
		return path, nil
	}
	return "", errors.New("请求文件名多次冲突")
}

// requestDir is $XDG_RUNTIME_DIR/guix-center, or a directory of the
// user's own under the temporary directory when the runtime directory
// is not set; it must belong to the user.
func requestDir() (string, error) {
	var dir string
	if rt := os.Getenv("XDG_RUNTIME_DIR"); rt != "" {
		dir = filepath.Join(rt, "guix-center")
	} else {
		dir = filepath.Join(os.TempDir(), "guix-center-"+strconv.Itoa(os.Getuid()))
	}
	if err := os.MkdirAll(dir, ownerOnly); err != nil {
		return "", err
	}
	st, err := os.Stat(dir)
	if err != nil {
		return "", err
	}
	if !st.IsDir() || fileOwner(st) != uint32(os.Getuid()) {
		return "", fmt.Errorf("请求目录 %s 不属于当前用户", dir)
	}
	return dir, nil
}

// secret is a password on its way to sudo's standard input: one line,
// then end of input. wipe clears the bytes once the job is over.
type secret struct {
	all  []byte
	rest []byte
}

func newSecret(pw string) *secret {
	b := []byte(strings.TrimSuffix(strings.TrimSuffix(pw, "\n"), "\r") + "\n")
	return &secret{all: b, rest: b}
}

func (s *secret) Read(p []byte) (int, error) {
	if len(s.rest) == 0 {
		return 0, io.EOF
	}
	n := copy(p, s.rest)
	s.rest = s.rest[n:]
	return n, nil
}

func (s *secret) wipe() { clear(s.all) }
