// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"bytes"
	"crypto/sha256"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/shinebreaker/guix-center/internal/atomicfile"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

type writePlan struct {
	rel  string
	perm os.FileMode
	data []byte
	src  *sexp.Source
}

func writeChangesFiles(repo *Repo, changes []Change, expected map[string][32]byte) (map[string]*File, error) {
	if repo == nil {
		return nil, fmt.Errorf("仓库为空: %w", errs.ErrValidation)
	}
	root, err := os.OpenRoot(repo.Root)
	if err != nil {
		return nil, err
	}
	defer root.Close()
	plans := make([]writePlan, 0, len(changes))
	seen := make(map[string]bool)
	for _, change := range changes {
		rel, err := cleanChangePath(change.File)
		if err != nil {
			return nil, err
		}
		if seen[rel] {
			return nil, fmt.Errorf("同一个文件在一次写入中出现两次: %s: %w", rel, errs.ErrValidation)
		}
		seen[rel] = true
		var parsed *sexp.Source
		if strings.HasSuffix(rel, ".scm") {
			if imbalance := sexp.Balance(change.New); len(imbalance) > 0 {
				first := imbalance[0]
				return nil, fmt.Errorf("%s:%d:%d: %s: %w", rel, first.Line, first.Col, first.Message, errs.ErrValidation)
			}
			parsed, err = sexp.Parse(change.New)
			if err != nil {
				return nil, fmt.Errorf("%s: %w", rel, err)
			}
		}
		info, err := root.Lstat(rel)
		if err != nil && !os.IsNotExist(err) {
			return nil, err
		}
		exists := err == nil
		perm := os.FileMode(0o600)
		if exists {
			if !info.Mode().IsRegular() {
				return nil, fmt.Errorf("%s 不是普通文件: %w", rel, errs.ErrUnsupportedShape)
			}
			perm = info.Mode().Perm()
		}
		if change.Old == nil {
			if exists {
				return nil, fmt.Errorf("%s 已被外部创建: %w", rel, errs.ErrChangedExternally)
			}
		} else {
			if !exists {
				return nil, fmt.Errorf("%s 已被外部删除: %w", rel, errs.ErrChangedExternally)
			}
			current, err := root.ReadFile(rel)
			if err != nil {
				return nil, err
			}
			want, ok := expected[rel]
			if !ok {
				want = sha256.Sum256(change.Old)
			}
			if sha256.Sum256(current) != want {
				return nil, fmt.Errorf("%s 的 sha256 与加载时不同: %w", rel, errs.ErrChangedExternally)
			}
			if !bytes.Equal(current, change.Old) {
				return nil, fmt.Errorf("%s 的内容与加载时不同: %w", rel, errs.ErrChangedExternally)
			}
		}
		plans = append(plans, writePlan{rel: rel, perm: perm, data: change.New, src: parsed})
	}
	written := make(map[string]*File, len(plans))
	for _, plan := range plans {
		if err := root.MkdirAll(filepath.Dir(plan.rel), 0o755); err != nil {
			return nil, err
		}
		if err := atomicfile.WriteFileIn(root, plan.rel, plan.data, plan.perm); err != nil {
			return nil, fmt.Errorf("%s: %w", plan.rel, err)
		}
		if plan.src != nil {
			f := &File{
				Path:   plan.rel,
				Data:   plan.data,
				SHA256: sha256.Sum256(plan.data),
				Size:   int64(len(plan.data)),
				Src:    plan.src,
			}
			if info, err := root.Lstat(plan.rel); err == nil {
				f.ModTime = info.ModTime()
			}
			written[plan.rel] = f
		}
	}
	return written, nil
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
