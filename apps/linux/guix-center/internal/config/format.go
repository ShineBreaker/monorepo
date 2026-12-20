// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"bytes"
	"fmt"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// format.go: formatting as a configuration operation. The formatter is
// syntax-level and region-first: everyday formatting rewrites exactly the
// define the user looks at, and the whole-file operation exists only for
// the maintenance page. Both go through the same atomic write path as
// every other edit, so the snapshot history records them and external
// modification still fails closed.

// FormatDefine reformats the collection's define including its doc
// comment block. The replacement is exactly the define's byte region;
// everything outside stays untouched.
func (m *Model) FormatDefine(collID string) ([]Change, error) {
	col, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	if col.Define == "" {
		return nil, fmt.Errorf("%s 没有顶层 define，不能格式化: %w", collID, errs.ErrUnsupportedShape)
	}
	loc, err := m.locateDefineSnippet(col)
	if err != nil {
		return nil, err
	}
	indent := columnOf(loc.file.Data, loc.start)
	formatted, err := sexp.FormatRange(loc.file.Data, loc.start, loc.target.End, indent)
	if err != nil {
		return nil, err
	}
	if bytes.Equal(formatted, loc.file.Data[loc.start:loc.target.End]) {
		return nil, nil
	}
	updated := sexp.Replace(loc.file.Data, loc.start, loc.target.End, formatted)
	change, err := m.change(col.File, updated, "格式化 "+col.Define, col.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// FormatFiles reformats every managed file and returns one change per
// file that actually moved. Files that fail to parse or contain no forms
// are skipped rather than rewritten; the caller reports their names.
// This is the whole-file operation behind the maintenance page button.
func (m *Model) FormatFiles() ([]Change, []string, error) {
	var changes []Change
	var skipped []string
	for rel, fm := range m.Files {
		if fm == nil || fm.Src == nil {
			continue
		}
		formatted, err := sexp.FormatFile(fm.Data)
		if err != nil {
			skipped = append(skipped, rel)
			continue
		}
		if bytes.Equal(formatted, fm.Data) {
			continue
		}
		change, err := m.change(rel, formatted, "格式化整个文件", "")
		if err != nil {
			return changes, skipped, err
		}
		changes = append(changes, change)
	}
	return changes, skipped, nil
}

// columnOf is the display column of the byte at off.
func columnOf(data []byte, off int) int {
	col := 0
	for i := off - 1; i >= 0 && data[i] != '\n'; i-- {
		col++
	}
	return col
}
