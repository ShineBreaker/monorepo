// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"bytes"
	"crypto/sha256"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

type writePlan struct {
	rel  string
	abs  string
	data []byte
}

func writeChanges(repo *Repo, changes []Change, expected map[string][32]byte) error {
	if repo == nil {
		return fmt.Errorf("仓库为空: %w", errs.ErrValidation)
	}
	plans := make([]writePlan, 0, len(changes))
	seen := make(map[string]bool)
	for _, change := range changes {
		rel, err := cleanChangePath(change.File)
		if err != nil {
			return err
		}
		if seen[rel] {
			return fmt.Errorf("同一个文件在一次写入中出现两次: %s: %w", rel, errs.ErrValidation)
		}
		seen[rel] = true
		abs := filepath.Join(repo.Root, filepath.FromSlash(rel))
		if _, err := relativePath(repo.Root, abs); err != nil {
			return err
		}
		if strings.HasSuffix(rel, ".scm") {
			if imbalance := sexp.Balance(change.New); len(imbalance) > 0 {
				first := imbalance[0]
				return fmt.Errorf("%s:%d:%d: %s: %w", rel, first.Line, first.Col, first.Message, errs.ErrValidation)
			}
			if _, err := sexp.Parse(change.New); err != nil {
				return fmt.Errorf("%s: %w", rel, err)
			}
		}
		exists := isFile(abs)
		if change.Old == nil {
			if exists {
				return fmt.Errorf("%s 已被外部创建: %w", rel, errs.ErrChangedExternally)
			}
		} else {
			if !exists {
				return fmt.Errorf("%s 已被外部删除: %w", rel, errs.ErrChangedExternally)
			}
			current, err := os.ReadFile(abs)
			if err != nil {
				return err
			}
			want, ok := expected[rel]
			if !ok {
				want = sha256.Sum256(change.Old)
			}
			if sha256.Sum256(current) != want {
				return fmt.Errorf("%s 的 sha256 与加载时不同: %w", rel, errs.ErrChangedExternally)
			}
			if !bytes.Equal(current, change.Old) {
				return fmt.Errorf("%s 的内容与加载时不同: %w", rel, errs.ErrChangedExternally)
			}
		}
		plans = append(plans, writePlan{rel: rel, abs: abs, data: change.New})
	}
	for _, plan := range plans {
		if err := atomicWrite(plan.abs, plan.data); err != nil {
			return fmt.Errorf("%s: %w", plan.rel, err)
		}
	}
	return nil
}

func cleanChangePath(path string) (string, error) {
	if path == "" || filepath.IsAbs(path) {
		return "", fmt.Errorf("文件路径 %q 无效: %w", path, errs.ErrValidation)
	}
	rel := filepath.ToSlash(filepath.Clean(path))
	if rel == ".." || strings.HasPrefix(rel, "../") || rel == "." {
		return "", fmt.Errorf("文件路径 %q 在仓库之外: %w", path, errs.ErrValidation)
	}
	return rel, nil
}

func atomicWrite(path string, data []byte) error {
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return err
	}
	tmp, err := os.CreateTemp(dir, "."+filepath.Base(path)+".tmp-*")
	if err != nil {
		return err
	}
	name := tmp.Name()
	remove := true
	defer func() {
		tmp.Close()
		if remove {
			os.Remove(name)
		}
	}()
	if err := tmp.Chmod(0o600); err != nil {
		return err
	}
	if _, err := tmp.Write(data); err != nil {
		return err
	}
	if err := tmp.Sync(); err != nil {
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	if err := os.Rename(name, path); err != nil {
		return err
	}
	remove = false
	return nil
}
