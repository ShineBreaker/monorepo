// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package buildtree

import _ "embed"

// runnerScript is the Guile program handed to `guix repl`: it turns
// Guix's build-event port into JSON lines. It is written to a temporary
// file at run time because `guix repl` takes a file name.
//
//go:embed runner.scm
var runnerScript []byte

// RunnerScript returns the embedded Guile runner source.
func RunnerScript() []byte { return runnerScript }
