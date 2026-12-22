// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"crypto/sha256"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path"
	"slices"
	"strings"

	"github.com/shinebreaker/guix-center/internal/atomicfile"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// maxRepoFileSize 是任意仓库文件可读可写的上限。配置文件没有这么大的，
// 超过它的多半是二进制产物或归档。
const maxRepoFileSize = 2 << 20

// ReadRepoFile reads any regular non-binary text file inside the open
// repository, returning its content, sha256 digest and execute permission.
func (a *App) ReadRepoFile(relPath string) (RepoFileContent, error) {
	m := a.Model()
	if m == nil {
		return RepoFileContent{}, errs.ErrNotFound
	}
	if err := repoFilePath(relPath); err != nil {
		return RepoFileContent{}, err
	}
	root, err := os.OpenRoot(m.Repo.Root)
	if err != nil {
		return RepoFileContent{}, err
	}
	defer root.Close()
	info, err := root.Stat(relPath)
	if err != nil {
		return RepoFileContent{}, err
	}
	if !info.Mode().IsRegular() {
		return RepoFileContent{}, fmt.Errorf("%s 不是常规文件: %w", relPath, errs.ErrUnsupportedShape)
	}
	if info.Size() > maxRepoFileSize {
		return RepoFileContent{}, fmt.Errorf("%s 超过 %d 字节: %w", relPath, maxRepoFileSize, errs.ErrUnsupportedShape)
	}
	data, err := root.ReadFile(relPath)
	if err != nil {
		return RepoFileContent{}, err
	}
	if !textHead(data) {
		return RepoFileContent{}, fmt.Errorf("%s 不是文本文件: %w", relPath, errs.ErrUnsupportedShape)
	}
	return RepoFileContent{
		Path:       relPath,
		Data:       data,
		SHA256:     sha256.Sum256(data),
		Executable: info.Mode().Perm()&0o111 != 0,
	}, nil
}

// WriteRepoFile atomically writes data to relPath inside the open repository,
// verifying expectedSHA against the current file on disk (unless creating a
// new file), preserving existing execute permissions, snapshotting to
// refs/guix-center/history, and refreshing model/files/git state.
func (a *App) WriteRepoFile(relPath string, data []byte, expectedSHA [32]byte, opts WriteFileOptions) error {
	a.repoMu.Lock()
	defer a.repoMu.Unlock()
	return a.writeRepoFileLocked(relPath, data, expectedSHA, opts)
}

func (a *App) writeRepoFileLocked(relPath string, data []byte, expectedSHA [32]byte, opts WriteFileOptions) error {
	m := a.Model()
	if m == nil {
		return errs.ErrNotFound
	}
	if err := repoFilePath(relPath); err != nil {
		return err
	}
	if len(data) > maxRepoFileSize {
		return fmt.Errorf("%s 超过 %d 字节: %w", relPath, maxRepoFileSize, errs.ErrUnsupportedShape)
	}
	root, err := os.OpenRoot(m.Repo.Root)
	if err != nil {
		return err
	}
	defer root.Close()

	mode, err := repoFileWriteMode(root, relPath, expectedSHA, opts)
	if err != nil {
		if errors.Is(err, errs.ErrChangedExternally) {
			a.emit(Event{Kind: Conflict, Err: err})
		}
		return err
	}
	// 已有文件保留自己的位；调用方要求可执行时补上执行位。
	if opts.Executable {
		mode |= 0o111
	}

	files := snapshotFilesOf(m, nil)
	files = append(files, relPath)
	slices.Sort(files)
	files = slices.Compact(files)
	a.ensureBaseline(m, files)

	if dir := path.Dir(relPath); dir != "." {
		if err := root.MkdirAll(dir, 0o755); err != nil {
			return err
		}
	}
	if err := writeFileInMode(root, relPath, data, mode); err != nil {
		return fmt.Errorf("写入 %s: %w", relPath, err)
	}
	summary := opts.Summary
	if summary == "" {
		summary = "编辑文件 " + relPath
	}
	a.snapshotAfterWrite(m, files, summary)
	a.rereadAll()
	a.RefreshPending()
	a.GitStatus()
	return nil
}

// repoFileWriteMode resolves the permission the write must land with, checking
// the current file against expectedSHA on the way. An existing file keeps its
// own bits (+x included); a new file takes the caller's choice. A caller that
// asks for Executable on an existing file gets the execute bits added.
func repoFileWriteMode(root *os.Root, relPath string, expectedSHA [32]byte, opts WriteFileOptions) (fs.FileMode, error) {
	info, err := root.Lstat(relPath)
	if errors.Is(err, os.ErrNotExist) {
		if !opts.Create {
			return 0, fmt.Errorf("%s: %w", relPath, errs.ErrNotFound)
		}
		if opts.Executable {
			return 0o755, nil
		}
		return 0o644, nil
	}
	if err != nil {
		return 0, err
	}
	if !info.Mode().IsRegular() {
		return 0, fmt.Errorf("%s 不是常规文件: %w", relPath, errs.ErrUnsupportedShape)
	}
	current, err := root.ReadFile(relPath)
	if err != nil {
		return 0, err
	}
	if sha256.Sum256(current) != expectedSHA {
		return 0, fmt.Errorf("%s: %w", relPath, errs.ErrChangedExternally)
	}
	mode := info.Mode().Perm()
	if mode == 0 {
		mode = 0o644
	}
	return mode, nil
}

// writeFileInMode publishes a repository file atomically. atomicfile creates the
// sibling temporary file, whose bits go through the umask, so the permission is
// set once more on the published file: a script keeps +x whatever the umask is.
func writeFileInMode(root *os.Root, relPath string, data []byte, perm fs.FileMode) error {
	if err := atomicfile.WriteFileIn(root, relPath, data, perm); err != nil {
		return err
	}
	return root.Chmod(relPath, perm)
}

// repoFilePath validates relPath as a repository-relative path outside .git.
func repoFilePath(relPath string) error {
	if !fs.ValidPath(relPath) || relPath == "." {
		return fmt.Errorf("%q 不是仓库相对路径: %w", relPath, errs.ErrValidation)
	}
	for _, part := range strings.Split(relPath, "/") {
		if part == ".git" {
			return fmt.Errorf("%q 指向 .git: %w", relPath, errs.ErrValidation)
		}
	}
	return nil
}
