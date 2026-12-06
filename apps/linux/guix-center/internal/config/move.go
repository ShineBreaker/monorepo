// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"bytes"
	"fmt"
	"path/filepath"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// byteRange is a half-open byte range to remove from a file.
type byteRange struct {
	start int
	end   int
}

// moveEntry is one service entry captured before any bytes change.
type moveEntry struct {
	collection *Collection
	node       *sexp.Node
	text       string
}

// moveServices moves service entries between defines: it deletes each
// entry's exact bytes from its source list, creates the target define when
// it is missing, inserts the entries into the target collection, and adds
// the target define to the environment's services reference when the
// source define was referenced there. The source entry's own formatting is
// copied verbatim. The changes are whole-file Changes, so the ordinary
// write path validates and writes them; callers must reload the model to
// observe the move.
func (m *Model) moveServices(items []ServiceRef, targetFile, targetDefine string) ([]Change, error) {
	if len(items) == 0 {
		return nil, fmt.Errorf("没有要移动的服务: %w", errs.ErrValidation)
	}
	targetFile = filepath.ToSlash(filepath.Clean(targetFile))
	if targetFile == "." || targetFile == "" {
		return nil, fmt.Errorf("目标文件为空: %w", errs.ErrValidation)
	}
	targetDefine = strings.TrimSpace(targetDefine)
	if !validSymbolToken(targetDefine) || targetDefine == "" {
		return nil, fmt.Errorf("目标 define 名 %q 无效: %w", targetDefine, errs.ErrValidation)
	}
	targetFileState := m.Files[targetFile]
	if targetFileState == nil {
		return nil, fmt.Errorf("目标文件 %s 不在模型里: %w", targetFile, errs.ErrNotFound)
	}
	target := m.serviceCollectionAt(targetFile, targetDefine)
	if target == nil && m.defineExists(targetDefine) {
		return nil, fmt.Errorf("define %s 已存在于别处，不能重名新建: %w", targetDefine, errs.ErrValidation)
	}

	var entries []moveEntry
	seenCollection := map[string]bool{}
	var sources []*Collection
	for _, ref := range items {
		c, err := m.collection(ref.CollectionID)
		if err != nil {
			return nil, err
		}
		if c.Kind != Services {
			return nil, fmt.Errorf("%s 不是服务集合: %w", ref.CollectionID, errs.ErrUnsupportedShape)
		}
		if c.Define == "" {
			return nil, fmt.Errorf("%s 没有 define 来源，不能移动: %w", ref.CollectionID, errs.ErrUnsupportedShape)
		}
		if ref.Index < 0 || ref.Index >= len(c.Services) {
			return nil, fmt.Errorf("%s 第 %d 项不存在: %w", ref.CollectionID, ref.Index, errs.ErrNotFound)
		}
		node := c.Services[ref.Index]
		if c.foreignNode(node) {
			return nil, fmt.Errorf("%s 第 %d 项来自符号引用的 define，不能移动: %w", ref.CollectionID, ref.Index, errs.ErrUnsupportedShape)
		}
		file := m.Files[c.File]
		if file == nil || node.Start < 0 || node.End > len(file.Data) || node.Start >= node.End {
			return nil, fmt.Errorf("%s 第 %d 项字节区间无效: %w", ref.CollectionID, ref.Index, errs.ErrValidation)
		}
		entries = append(entries, moveEntry{collection: c, node: node, text: strings.TrimSpace(string(file.Data[node.Start:node.End]))})
		if !seenCollection[c.ID] {
			seenCollection[c.ID] = true
			sources = append(sources, c)
		}
	}

	working := make(map[string][]byte)
	dataOf := func(file string) []byte {
		if data, ok := working[file]; ok {
			return data
		}
		data := m.Files[file].Data
		working[file] = data
		return data
	}

	// Delete source entries first. Ranges are computed on the original
	// bytes, then applied from the end so earlier offsets stay valid.
	ranges := make(map[string][]byteRange)
	for _, c := range sources {
		var targets []*sexp.Node
		for _, entry := range entries {
			if entry.collection == c {
				targets = append(targets, entry.node)
			}
		}
		found, err := serviceRemovalRanges(dataOf(c.File), c.Node, targets)
		if err != nil {
			return nil, err
		}
		ranges[c.File] = append(ranges[c.File], found...)
	}
	for file, fileRanges := range ranges {
		data := dataOf(file)
		for _, r := range mergeRanges(fileRanges) {
			data = sexp.Remove(data, r.start, r.end)
		}
		working[file] = data
	}

	// Create the target define when the target file does not have it yet.
	if target == nil {
		data := dataOf(targetFile)
		prefix := ""
		if len(data) > 0 && data[len(data)-1] != '\n' {
			prefix = "\n"
		}
		data = sexp.Insert(data, len(data), []byte(prefix+"(define "+targetDefine+" (append (list)))\n"))
		working[targetFile] = data
	}

	// Insert the captured entries in selection order, reparsing the target
	// file after each insertion so the next insertion sees fresh offsets.
	for _, entry := range entries {
		data := dataOf(targetFile)
		value, err := findDefineValue(data, targetDefine)
		if err != nil {
			return nil, err
		}
		data, err = insertCollectionItem(data, value, entry.text, Services)
		if err != nil {
			return nil, fmt.Errorf("插入服务到 %s: %w", targetDefine, err)
		}
		working[targetFile] = data
	}

	// The source define was reachable from the environment's services
	// field; the target define must be reachable too, or the moved entries
	// silently disappear from the environment.
	for _, c := range sources {
		env := m.environment(c.Layer)
		if env == nil {
			continue
		}
		field := environmentField(env, "services")
		if field == nil {
			continue
		}
		refs := fieldRefs(fieldValue(field))
		if !containsString(refs, c.Define) {
			continue
		}
		updated, err := attachReference(dataOf(env.file), c.Layer, "services", targetDefine)
		if err != nil {
			return nil, err
		}
		working[env.file] = updated
	}

	files := make([]string, 0, len(working))
	for file := range working {
		files = append(files, file)
	}
	sort.Strings(files)
	var changes []Change
	for _, file := range files {
		if bytes.Equal(m.Files[file].Data, working[file]) {
			continue
		}
		change, err := m.change(file, working[file], fmt.Sprintf("移动 %d 个服务到 %s", len(entries), targetDefine), targetFile+"#"+targetDefine)
		if err != nil {
			return nil, err
		}
		changes = append(changes, change)
	}
	if len(changes) == 0 {
		return nil, fmt.Errorf("服务没有移动: %w", errs.ErrValidation)
	}
	return changes, nil
}

// serviceCollectionAt finds a Services collection by file and define.
func (m *Model) serviceCollectionAt(file, define string) *Collection {
	for i := range m.Collections {
		c := &m.Collections[i]
		if c.Kind == Services && c.File == file && c.Define == define {
			return c
		}
	}
	return nil
}

// defineExists reports whether any loaded file has a top-level define name.
func (m *Model) defineExists(name string) bool {
	return len(m.defines[name]) > 0
}

// findDefineValue parses data and returns the value of the named top-level
// define. It is used after each insertion because node offsets move.
func findDefineValue(data []byte, name string) (*sexp.Node, error) {
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, err
	}
	for _, form := range src.Root.Forms() {
		got, ok := form.DefineName()
		if ok && got == name {
			value := valueOf(form)
			if value == nil {
				break
			}
			return value, nil
		}
	}
	return nil, fmt.Errorf("define %s 不存在: %w", name, errs.ErrNotFound)
}

// serviceRemovalRanges computes the byte ranges that remove targets from
// a collection's editable list anchors. The ranges are on src's original
// bytes and are merged by the caller.
func serviceRemovalRanges(src []byte, node *sexp.Node, targets []*sexp.Node) ([]byteRange, error) {
	if node == nil || node.Kind != sexp.List {
		return nil, fmt.Errorf("集合节点不是列表: %w", errs.ErrUnsupportedShape)
	}
	want := make(map[*sexp.Node]bool, len(targets))
	for _, target := range targets {
		want[target] = true
	}
	var out []byteRange
	add := func(list, target *sexp.Node) error {
		r, err := removeNodeRange(src, list, target)
		if err != nil {
			return err
		}
		out = append(out, r)
		return nil
	}
	c := compoundOf(node)
	if c == nil {
		for _, target := range targets {
			if err := add(node, target); err != nil {
				return nil, err
			}
		}
		return out, nil
	}
	for _, a := range c.anchors {
		if !a.editable {
			continue
		}
		for _, item := range a.items {
			if !want[item] {
				continue
			}
			switch a.head {
			case "list":
				if err := add(a.node, item); err != nil {
					return nil, err
				}
			case "arg":
				if err := add(a.parent, item); err != nil {
					return nil, err
				}
			default:
				return nil, fmt.Errorf("服务条目所在的锚点不能移动: %w", errs.ErrUnsupportedShape)
			}
		}
	}
	if len(out) != len(targets) {
		return nil, fmt.Errorf("服务条目不在集合的可编辑列表里: %w", errs.ErrUnsupportedShape)
	}
	return out, nil
}

// removeNodeRange is the byte range removeNode deletes for target.
func removeNodeRange(src []byte, list, target *sexp.Node) (byteRange, error) {
	if list == nil || list.Kind != sexp.List {
		return byteRange{}, fmt.Errorf("节点不是列表: %w", errs.ErrUnsupportedShape)
	}
	data := dataNodes(list)
	i := -1
	for j, node := range data {
		if node == target {
			i = j
			break
		}
	}
	if i < 0 {
		return byteRange{}, fmt.Errorf("要移除的项不是集合的直接元素: %w", errs.ErrUnsupportedShape)
	}
	if len(data) == 1 {
		return byteRange{start: dataStart(list), end: list.Close}, nil
	}
	if i < len(data)-1 {
		return byteRange{start: data[i].Start, end: data[i+1].Start}, nil
	}
	return byteRange{start: data[i-1].End, end: data[i].End}, nil
}

// mergeRanges sorts ranges and merges overlaps so removals do not shift
// one another.
func mergeRanges(ranges []byteRange) []byteRange {
	if len(ranges) == 0 {
		return nil
	}
	sort.Slice(ranges, func(i, j int) bool { return ranges[i].start < ranges[j].start })
	out := []byteRange{ranges[0]}
	for _, r := range ranges[1:] {
		last := &out[len(out)-1]
		if r.start <= last.end {
			if r.end > last.end {
				last.end = r.end
			}
			continue
		}
		out = append(out, r)
	}
	return out
}
