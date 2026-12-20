// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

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

// diagnostics retains the first non-empty message and the highest-priority
// authentication failure seen so far, regardless of command output volume.
type diagnostics struct {
	first string
	pk    pkKind
	sudo  sudoKind
}

func (d *diagnostics) observePk(line string) {
	if d.first == "" {
		d.first = strings.TrimSpace(line)
	}
	if d.pk == pkDenied {
		return
	}
	low := strings.ToLower(line)
	switch {
	case containsAny(low, deniedMarks):
		d.pk = pkDenied
	case containsAny(low, unusableMarks):
		d.pk = pkUnusable
	default:
		for _, prefix := range pkexecLeads {
			if strings.HasPrefix(low, prefix) {
				d.pk = pkUnusable
				break
			}
		}
	}
}

func (d diagnostics) polkit(code int) (pkKind, string) {
	if (code != 126 && code != 127) || strings.HasPrefix(d.first, helperName+":") {
		return pkNone, d.first
	}
	return d.pk, d.first
}

func containsAny(s string, marks []string) bool {
	for _, m := range marks {
		if strings.Contains(s, m) {
			return true
		}
	}
	return false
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

func (d *diagnostics) observeSudo(line string) {
	if d.first == "" {
		d.first = strings.TrimSpace(line)
	}
	low := strings.ToLower(line)
	switch {
	case strings.Contains(low, "a password is required"):
		d.sudo = sudoNeedsPassword
	case d.sudo == sudoNeedsPassword:
	case strings.Contains(low, "incorrect password attempt"), strings.Contains(low, "sorry, try again"), strings.Contains(low, "authentication failure"):
		d.sudo = sudoWrongPassword
	case d.sudo == sudoWrongPassword:
	case strings.Contains(low, "sudoers"), strings.Contains(low, "not allowed to execute"):
		d.sudo = sudoDenied
	}
}

func (d diagnostics) password(code int) (sudoKind, string) {
	if d.first == "" {
		return d.sudo, "退出码 " + strconv.Itoa(code)
	}
	return d.sudo, d.first
}
