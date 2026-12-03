// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package priv

import (
	"strconv"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// pkexecName is the program of the polkit path, looked up on PATH when
// it runs; tests put a fake first on PATH.
const pkexecName = "pkexec"

// pkKind is what pkexec's stderr says about its failure.
type pkKind int

const (
	pkNone     pkKind = iota // not pkexec's failure: the helper or the command ran
	pkDenied                 // the user dismissed the dialog, or is not authorized
	pkUnusable               // polkit cannot be used in this session at all
)

// deniedMarks are pkexec reporting the dialog was dismissed or the
// authorization refused.
var deniedMarks = []string{
	"not authorized", "request dismissed", "dismissed",
	"cancelled", "canceled", "authentication failed",
}

// unusableMarks are pkexec reporting no authentication agent, no
// daemon, no policy, or an environment it refuses.
var unusableMarks = []string{
	"no authentication agent found",
	"error getting authority", "error enumerating actions", "error checking for authorization",
	"error creating textual authentication agent", "error registering local authentication agent",
	"/etc/shells", "suspicious content", "must be setuid root", "refusing to render service",
}

// pkexecLeads are how pkexec's remaining messages start (polkit 121 and
// earlier versions).
var pkexecLeads = []string{
	"error ", "cannot run program", "the value for", "pkexec ", "refusing to render", "user `", "** ",
}

// classifyPkexec separates a failure of pkexec from a failure of what
// it ran. pkexec exits with 126 or 127 when it did not run the program;
// the helper prefixes its own messages with its name.
func classifyPkexec(code int, stderr string) (pkKind, string) {
	reason := firstLine(stderr)
	if code != 126 && code != 127 {
		return pkNone, reason
	}
	if strings.HasPrefix(reason, helperName+":") {
		return pkNone, reason
	}
	return pkKindOf(stderr), reason
}

// pkKindOf classifies pkexec's stderr.
func pkKindOf(stderr string) pkKind {
	low := strings.ToLower(stderr)
	switch {
	case containsAny(low, deniedMarks):
		return pkDenied
	case containsAny(low, unusableMarks), hasLead(low, pkexecLeads):
		return pkUnusable
	}
	return pkNone
}

func containsAny(s string, marks []string) bool {
	for _, m := range marks {
		if strings.Contains(s, m) {
			return true
		}
	}
	return false
}

// hasLead tells whether a line of s starts with one of leads.
func hasLead(s string, leads []string) bool {
	for _, line := range strings.Split(s, "\n") {
		for _, l := range leads {
			if strings.HasPrefix(line, l) {
				return true
			}
		}
	}
	return false
}

// firstLine is the first non-empty line of stderr, for a message.
func firstLine(stderr string) string {
	for _, line := range strings.Split(stderr, "\n") {
		if line = strings.TrimSpace(line); line != "" {
			return line
		}
	}
	return ""
}

// polkitFailure is pkexec failing for a reason that is neither the
// user's nor the command's doing; errors.Is matches it to
// ErrNoAuthAgent, which is what lets run fall back to the password
// dialog.
type polkitFailure struct {
	reason string
}

func (e *polkitFailure) Error() string { return e.reason }

func (e *polkitFailure) Is(target error) bool { return target == errs.ErrNoAuthAgent }

// sudoKind is what sudo's stderr says about a failure.
type sudoKind int

const (
	sudoOther         sudoKind = iota // anything else: final
	sudoNeedsPassword                 // sudo -n without a valid credential
	sudoWrongPassword                 // the password sent was refused
	sudoDenied                        // the user may not use sudo for this
)

// classifySudo reads sudo's stderr after a non-zero exit. The output of
// the command is in the same stderr; only sudo's own sentences count.
func classifySudo(code int, stderr string) (sudoKind, string) {
	low := strings.ToLower(stderr)
	text := firstLine(stderr)
	if text == "" {
		text = "退出码 " + strconv.Itoa(code)
	}
	switch {
	case strings.Contains(low, "a password is required"):
		return sudoNeedsPassword, text
	case strings.Contains(low, "incorrect password attempt"), strings.Contains(low, "sorry, try again"), strings.Contains(low, "authentication failure"):
		return sudoWrongPassword, text
	case strings.Contains(low, "sudoers"), strings.Contains(low, "not allowed to execute"):
		return sudoDenied, text
	}
	return sudoOther, text
}
