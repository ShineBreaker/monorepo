// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

func (m *Model) extractAssets(file string, n *sexp.Node) []AssetRef {
	return nil
}

func (m *Model) serviceAssets(collID string, index int) []AssetRef {
	return nil
}

func (m *Model) setPlainFileContent(file string, nodeStart, nodeEnd int, content string) ([]Change, error) {
	return nil, errs.ErrNotImplemented
}

func (m *Model) missingAssets() []AssetRef {
	return nil
}

func (m *Model) assetIssues() []Issue {
	return nil
}
