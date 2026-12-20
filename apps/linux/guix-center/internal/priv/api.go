// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package priv runs the commands that need root through the helper
// binary, which enforces the whitelist in whitelist.go. The client asks
// polkit first (pkexec, the desktop's authentication agent prompting);
// when polkit cannot be used it falls back to a password dialog of the
// interface and sudo -S, running the very same helper.
package priv

import (
	"context"
	"errors"
	"io"
)

// Mode chooses how privilege is obtained.
type Mode string

const (
	Auto     Mode = "auto"     // polkit, then the password dialog
	Polkit   Mode = "polkit"   // only polkit
	Password Mode = "password" // only the password dialog
)

// AskPassword shows the interface's password dialog and returns what the
// user typed; an empty string means cancelled.
type AskPassword func(ctx context.Context, prompt Prompt) (string, error)

// Prompt tells the dialog what will run, so the user sees the command
// they are approving.
type Prompt struct {
	Argv   []string
	Reason string // why polkit was not used, in the password fallback
}

// Client runs privileged requests.
type Client struct {
	HelperPath string // absolute path of guix-center-helper in the same package
	Mode       Mode
	Ask        AskPassword // nil means no fallback: polkit failure is final
	SudoPath   string      // "sudo" when empty
}

// Result is how a privileged command ended.
type Result struct {
	ExitCode int
	Via      string // "polkit" or "password"
	Err      error
}

// RequestRejected reports whether err is the helper's refusal of the
// request itself (a serve error frame): the session is still alive and
// healthy, so the caller must keep it, and repeating the same request as
// a one-shot cannot succeed.
func RequestRejected(err error) bool { return errors.Is(err, errRequestRejected) }

// Run executes req with root privileges, streaming the command's output
// to out. The request is validated before anything is asked for. With
// Mode Auto a pkexec failure that means polkit is unusable (no agent,
// daemon absent, policy missing) leads to the password dialog; a user
// who cancels the polkit dialog gets ErrElevationDenied with no fallback.
func (c *Client) Run(ctx context.Context, req Request, out io.Writer) (Result, error) {
	return c.run(ctx, req, out)
}

// Session is one elevation spent on a long-lived root helper: pkexec or
// the password prompt happens once at OpenSession, and every command of
// the batch—across retries, across builds longer than any credential
// cache—runs through the same process without asking again. Close ends
// the session and kills the helper. A session serves one command at a
// time; concurrent users need one session each.
type Session struct {
	s *session
}

// Run executes req through the session, streaming output to out.
func (s *Session) Run(ctx context.Context, req Request, out io.Writer) (Result, error) {
	return s.s.run(ctx, req, out)
}

// Close asks the helper to quit and kills it when it does not. It is
// safe to call more than once.
func (s *Session) Close() {
	if s != nil && s.s != nil {
		s.s.close()
	}
}
