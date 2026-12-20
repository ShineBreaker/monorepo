// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"fmt"
	"os"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// Registration is one collection's entry to write into a manual's
// collections list. Title follows the manuals' convention and lands as
// (title (zh-CN …)) when set; Domain is "network", "desktop", "system"
// or empty, and lands only on services entries.
type Registration struct {
	CollectionID string
	ModuleID     string
	Title        string
	Domain       string
}

// manualCollectionsList parses one module.scm and returns the list node
// of its (collections (list …)) form.
func manualCollectionsList(data []byte) (*sexp.Source, *sexp.Node, error) {
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, nil, err
	}
	for _, form := range src.Root.Forms() {
		if !form.IsList("guix-center-module") {
			continue
		}
		for _, item := range form.Forms()[1:] {
			if item.Kind != sexp.List || item.Head() != "collections" {
				continue
			}
			value := fieldValue(item)
			list := unwrapList(value)
			if list == nil {
				return nil, nil, fmt.Errorf("collections 必须是列表: %w", errs.ErrUnsupportedShape)
			}
			return src, list, nil
		}
		return nil, nil, fmt.Errorf("说明书没有 collections 键: %w", errs.ErrUnsupportedShape)
	}
	return nil, nil, fmt.Errorf("说明书没有 guix-center-module: %w", errs.ErrUnsupportedShape)
}

// registerCollections implements Model.RegisterCollections.
func (m *Model) registerCollections(regs []Registration) ([]Change, error) {
	if len(regs) == 0 {
		return nil, fmt.Errorf("登记清单为空: %w", errs.ErrValidation)
	}
	if m.Repo.DescriptorDir == "" {
		return nil, fmt.Errorf("仓库没有 guix-center/modules 目录: %w", errs.ErrNotFound)
	}
	manuals := map[string]string{}
	for _, mod := range m.Modules {
		rel, err := relativePath(m.Repo.Root, mod.File)
		if err != nil {
			return nil, err
		}
		manuals[mod.ID] = rel
	}
	if len(manuals) == 0 {
		return nil, fmt.Errorf("没有可用说明书: %w", errs.ErrNotFound)
	}

	// 逐条构造登记条目，按模块归组。
	type entry struct {
		text    string
		collID  string
		summary string
	}
	byModule := map[string][]entry{}
	order := []string{}
	for _, reg := range regs {
		coll, err := m.Collection(reg.CollectionID)
		if err != nil {
			return nil, err
		}
		if coll.Descriptor != "" {
			return nil, fmt.Errorf("%s 已在说明书 %s 登记: %w", reg.CollectionID, coll.Descriptor, errs.ErrValidation)
		}
		rel, ok := manuals[reg.ModuleID]
		if !ok {
			return nil, fmt.Errorf("说明书 %q 不存在: %w", reg.ModuleID, errs.ErrNotFound)
		}
		if coll.Define == "" {
			return nil, fmt.Errorf("%s 不属于任何 define，无法登记: %w", reg.CollectionID, errs.ErrUnsupportedShape)
		}
		switch coll.Kind {
		case Packages, Services, Strings, Alist, Users, Channels:
		default:
			return nil, fmt.Errorf("%s 的类型 %q 不在说明书词汇表里: %w", reg.CollectionID, coll.Kind, errs.ErrUnsupportedShape)
		}
		var b strings.Builder
		b.WriteString("(" + string(coll.Kind) + " (file " + sexp.QuoteString(coll.File) + ")\n")
		b.WriteString("           (define '" + coll.Define + ")")
		if reg.Title != "" {
			b.WriteString("\n           (title (zh-CN " + sexp.QuoteString(reg.Title) + "))")
		}
		if reg.Domain != "" {
			if coll.Kind != Services {
				return nil, fmt.Errorf("%s 不是服务集合，不能登记领域: %w", reg.CollectionID, errs.ErrValidation)
			}
			switch reg.Domain {
			case "network", "desktop", "system":
			default:
				return nil, fmt.Errorf("领域 %q 不是 network、desktop 或 system: %w", reg.Domain, errs.ErrValidation)
			}
			b.WriteString("\n           (domain '" + reg.Domain + ")")
		}
		b.WriteString(")")
		if _, seen := byModule[rel]; !seen {
			order = append(order, rel)
		}
		byModule[rel] = append(byModule[rel], entry{
			text:    b.String(),
			collID:  reg.CollectionID,
			summary: reg.ModuleID,
		})
	}

	// 每个目标模块一个 Change：条目连续追加，逐条重解析保持区间新鲜。
	sort.Strings(order)
	var changes []Change
	for _, rel := range order {
		abs := m.Repo.Abs(rel)
		data, err := os.ReadFile(abs)
		if err != nil {
			return nil, err
		}
		old := append([]byte(nil), data...)
		for _, e := range byModule[rel] {
			_, list, err := manualCollectionsList(data)
			if err != nil {
				return nil, fmt.Errorf("%s: %w", rel, err)
			}
			data, err = appendElement(data, list, e.text)
			if err != nil {
				return nil, fmt.Errorf("%s: %w", rel, err)
			}
		}
		ids := make([]string, 0, len(byModule[rel]))
		for _, e := range byModule[rel] {
			ids = append(ids, e.collID)
		}
		changes = append(changes, Change{
			File:    rel,
			Old:     old,
			New:     data,
			Summary: fmt.Sprintf("登记 %d 个集合到说明书 %s", len(ids), byModule[rel][0].summary),
			Source:  ids[0],
		})
	}
	return changes, nil
}
