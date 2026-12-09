// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package app

import "github.com/shinebreaker/guix-center/internal/errs"

// ReadRepoFile reads any regular non-binary text file inside the open
// repository, returning its content, sha256 digest and execute permission.
func (a *App) ReadRepoFile(relPath string) (RepoFileContent, error) {
	return RepoFileContent{}, errs.ErrNotImplemented
}

// WriteRepoFile atomically writes data to relPath inside the open repository,
// verifying expectedSHA against the current file on disk (unless creating a
// new file), preserving existing execute permissions, snapshotting to
// refs/guix-center/history, and refreshing model/files/git state.
func (a *App) WriteRepoFile(relPath string, data []byte, expectedSHA [32]byte, opts WriteFileOptions) error {
	return errs.ErrNotImplemented
}
