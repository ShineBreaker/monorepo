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
	"unicode"

	"github.com/shinebreaker/guix-center/internal/catalog"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

type baseSpec struct {
	layer   Layer
	kind    Kind
	define  string
	file    string
	title   string
	modules []string
}

func baseSpecs(hasHome bool) []baseSpec {
	specs := []baseSpec{
		{
			layer:  System,
			kind:   Packages,
			define: "%system-packages",
			file:   "modules/packages/guix/system.scm",
			title:  "系统软件包（基础集合）。",
		},
		{
			layer:   System,
			kind:    Services,
			define:  "%system-services",
			file:    "modules/services/guix/system.scm",
			title:   "系统服务（基础集合）。",
			modules: []string{"gnu", "services"},
		},
	}
	if hasHome {
		specs = append(specs,
			baseSpec{
				layer:  Home,
				kind:   Packages,
				define: "%home-packages",
				file:   "modules/packages/guix/home.scm",
				title:  "Home 软件包（基础集合）。",
			},
			baseSpec{
				layer:   Home,
				kind:    Services,
				define:  "%home-services",
				file:    "modules/services/guix/home.scm",
				title:   "Home 服务（基础集合）。",
				modules: []string{"gnu", "home", "services"},
			},
		)
	}
	return specs
}

func (m *Model) ensureBaseCollections() ([]Change, error) {
	if len(m.environments()) == 0 {
		return nil, fmt.Errorf("仓库里没有 operating-system 或 home-environment: %w", errs.ErrNotFound)
	}
	specs := baseSpecs(m.hasHome())
	working := make(map[string][]byte)
	original := make(map[string][]byte)
	var changes []Change
	for _, spec := range specs {
		if m.baseExists(spec.layer, spec.kind) {
			continue
		}
		path := spec.file
		source := path + "#" + spec.define
		created := false
		if c := m.collectionByDefine(spec.define, spec.kind); c != nil {
			path = c.File
			source = c.ID
		} else {
			if _, ok := m.Files[path]; ok {
				return nil, fmt.Errorf("%s 已在模型中: %w", path, errs.ErrChangedExternally)
			}
			if isFile(m.Repo.Abs(path)) {
				return nil, fmt.Errorf("%s 已存在于磁盘: %w", path, errs.ErrChangedExternally)
			}
			content := baseFileContent(spec)
			changes = append(changes, Change{
				File:    path,
				New:     []byte(content),
				Summary: "创建基础集合 " + spec.define,
				Source:  source,
			})
			created = true
		}
		env := m.environment(spec.layer)
		if env == nil {
			return nil, fmt.Errorf("%s 层没有入口: %w", spec.layer, errs.ErrNotFound)
		}
		field := "packages"
		if spec.kind == Services {
			field = "services"
		}
		data := working[env.file]
		if data == nil {
			data = m.Files[env.file].Data
			original[env.file] = data
		}
		if created {
			loadPath := relativeLoadPath(env.file, path)
			updated, err := ensureLoad(data, loadPath)
			if err != nil {
				return nil, err
			}
			data = updated
		}
		updated, err := attachReference(data, spec.layer, field, spec.define)
		if err != nil {
			return nil, err
		}
		working[env.file] = updated
	}
	files := make([]string, 0, len(working))
	for rel := range working {
		files = append(files, rel)
	}
	sort.Strings(files)
	for _, rel := range files {
		if bytes.Equal(original[rel], working[rel]) {
			continue
		}
		change, err := m.change(rel, working[rel], "接入基础集合", rel)
		if err != nil {
			return nil, err
		}
		changes = append(changes, change)
	}
	return changes, nil
}

func (m *Model) baseExists(layer Layer, kind Kind) bool {
	for _, c := range m.Collections {
		if c.Kind == kind && c.Layer == layer && c.Base {
			return true
		}
	}
	return false
}

func (m *Model) collectionByDefine(define string, kind Kind) *Collection {
	for i := range m.Collections {
		c := &m.Collections[i]
		if c.Define == define && c.Kind == kind {
			return c
		}
	}
	return nil
}

func baseFileContent(spec baseSpec) string {
	var b strings.Builder
	b.WriteString(";;; ")
	b.WriteString(spec.title)
	b.WriteString("\n\n")
	if len(spec.modules) > 0 {
		b.WriteString("(use-modules (")
		b.WriteString(strings.Join(spec.modules, " "))
		b.WriteString("))\n\n")
	}
	switch spec.kind {
	case Packages:
		fmt.Fprintf(&b, "(define %s (specifications->packages '()))\n", spec.define)
	case Services:
		fmt.Fprintf(&b, "(define %s (list))\n", spec.define)
	}
	return b.String()
}

// attachReference adds ref to the chosen field of the layer's
// environment, wrapping a bare variable and a literal value in append.
func attachReference(data []byte, layer Layer, field, ref string) ([]byte, error) {
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, err
	}
	var found *sexp.Node
	for _, form := range src.Root.Forms() {
		if name, ok := defineName(form); ok {
			_ = name
			value := valueOf(form)
			if value == nil {
				continue
			}
			if value.Head() == "operating-system" && layer == System {
				found = value
				break
			}
			if value.Head() == "home-environment" && layer == Home {
				found = value
				break
			}
		}
		if form.Head() == "operating-system" && layer == System {
			found = form
			break
		}
		if form.Head() == "home-environment" && layer == Home {
			found = form
			break
		}
	}
	if found == nil {
		return nil, fmt.Errorf("%s 层没有环境定义: %w", layer, errs.ErrNotFound)
	}
	fieldForm := found.Find(field)
	if fieldForm == nil {
		return nil, fmt.Errorf("%s 没有 %s 字段: %w", layer, field, errs.ErrNotFound)
	}
	value := fieldValue(fieldForm)
	if value == nil {
		return nil, fmt.Errorf("%s 字段没有值: %w", field, errs.ErrUnsupportedShape)
	}
	if value.Kind == sexp.Symbol {
		if value.Text == ref {
			return data, nil
		}
		replacement := "(append " + ref + " " + value.Text + ")"
		return sexp.Replace(data, value.Start, value.End, []byte(replacement)), nil
	}
	list := unwrapList(value)
	if list != nil && list.Head() == "append" {
		for _, item := range dataNodes(list) {
			if item.Kind == sexp.Symbol && item.Text == ref {
				return data, nil
			}
		}
		return appendElement(data, list, ref)
	}
	if list != nil {
		raw := string(data[value.Start:value.End])
		replacement := "(append " + ref + " " + raw + ")"
		return sexp.Replace(data, value.Start, value.End, []byte(replacement)), nil
	}
	return nil, fmt.Errorf("%s 字段的值无法接入 append: %w", field, errs.ErrUnsupportedShape)
}

func (m *Model) createCollectionChanges(layer Layer, kind Kind, channel, category, title, module string) ([]Change, string, error) {
	if kind != Packages && kind != Services {
		return nil, "", fmt.Errorf("只能新建包集合或服务集合: %w", errs.ErrUnsupportedShape)
	}
	if layer != System && layer != Home {
		return nil, "", fmt.Errorf("层 %q 无效: %w", layer, errs.ErrValidation)
	}
	channel = strings.TrimSpace(channel)
	category = strings.TrimSpace(category)
	if channel == "" || category == "" {
		return nil, "", fmt.Errorf("频道与分类不能为空: %w", errs.ErrValidation)
	}
	if !safeSegment(channel) || !safeSegment(category) {
		return nil, "", fmt.Errorf("频道 %q 或分类 %q 含非法字符: %w", channel, category, errs.ErrValidation)
	}
	if strings.ContainsAny(title, "\r\n\x00") {
		return nil, "", fmt.Errorf("集合标题 %q 含换行或控制字符: %w", title, errs.ErrValidation)
	}
	area := "packages"
	suffix := "-packages"
	if kind == Services {
		area = "services"
		suffix = "-services"
	}
	rel := filepath.ToSlash(filepath.Join("modules", area, channel, category+".scm"))
	if _, ok := m.Files[rel]; ok {
		return nil, "", fmt.Errorf("%s 已存在: %w", rel, errs.ErrChangedExternally)
	}
	if isFile(m.Repo.Abs(rel)) {
		return nil, "", fmt.Errorf("%s 已存在于磁盘: %w", rel, errs.ErrChangedExternally)
	}
	name := "%" + symbolName(category) + suffix
	id := rel + "#" + name
	if title == "" {
		title = categoryTitle(category)
	}
	var modules []string
	if kind == Services {
		for _, part := range strings.Fields(module) {
			if !validSymbolToken(part) {
				return nil, "", fmt.Errorf("模块名 %q 无效: %w", module, errs.ErrValidation)
			}
		}
		if len(strings.Fields(module)) > 0 {
			modules = strings.Fields(module)
		}
	}
	content := collectionFileContent(title, modules, name, kind)
	changes := []Change{{
		File:    rel,
		New:     []byte(content),
		Summary: "新建集合 " + title,
		Source:  id,
	}}
	env := m.environment(layer)
	if env == nil {
		return nil, "", fmt.Errorf("%s 层没有入口: %w", layer, errs.ErrNotFound)
	}
	field := "packages"
	if kind == Services {
		field = "services"
	}
	updated, err := ensureLoad(m.Files[env.file].Data, relativeLoadPath(env.file, rel))
	if err != nil {
		return nil, "", err
	}
	updated, err = attachReference(updated, layer, field, name)
	if err != nil {
		return nil, "", err
	}
	entryChange, err := m.change(env.file, updated, "接入集合 "+title, id)
	if err != nil {
		return nil, "", err
	}
	if !bytes.Equal(entryChange.Old, entryChange.New) {
		changes = append(changes, entryChange)
	}
	return changes, id, nil
}

func collectionFileContent(title string, modules []string, name string, kind Kind) string {
	var b strings.Builder
	b.WriteString(";;; ")
	b.WriteString(title)
	b.WriteString("\n\n")
	if len(modules) > 0 {
		b.WriteString("(use-modules (")
		b.WriteString(strings.Join(modules, " "))
		b.WriteString("))\n\n")
	}
	if kind == Services {
		fmt.Fprintf(&b, "(define %s (list))\n", name)
	} else {
		fmt.Fprintf(&b, "(define %s (specifications->packages '()))\n", name)
	}
	return b.String()
}

func safeSegment(s string) bool {
	if s == "" || s == "." || s == ".." {
		return false
	}
	for _, r := range s {
		if unicode.IsLetter(r) || unicode.IsDigit(r) {
			continue
		}
		switch r {
		case '-', '_', '.', '+':
			continue
		}
		return false
	}
	return true
}

func symbolName(s string) string {
	var b strings.Builder
	lastDash := false
	for _, r := range strings.ToLower(s) {
		switch {
		case unicode.IsLetter(r) || unicode.IsDigit(r):
			b.WriteRune(r)
			lastDash = false
		case r == '-' || r == '_':
			if !lastDash {
				b.WriteByte('-')
				lastDash = true
			}
		}
	}
	out := strings.Trim(b.String(), "-")
	if out == "" {
		out = "custom"
	}
	if out[0] >= '0' && out[0] <= '9' {
		out = "x" + out
	}
	return out
}

func (m *Model) suggestLanding(kind Kind, module string) (Landing, error) {
	var collections []*Collection
	for i := range m.Collections {
		if m.Collections[i].Kind == kind {
			collections = append(collections, &m.Collections[i])
		}
	}
	preferred := Shared
	switch kind {
	case Packages:
		if m.hasHome() {
			preferred = Home
		} else {
			preferred = System
		}
	case Services:
		if catalog.IsHomeModule(module) {
			preferred = Home
		} else {
			preferred = System
		}
	}
	channelRank := make(map[string]int)
	for _, c := range collections {
		if _, ok := channelRank[c.Channel]; !ok {
			channelRank[c.Channel] = len(channelRank)
		}
	}
	sort.SliceStable(collections, func(i, j int) bool {
		a, b := collections[i], collections[j]
		ra, rb := layerRank(a.Layer, preferred), layerRank(b.Layer, preferred)
		if ra != rb {
			return ra < rb
		}
		ca, cb := channelRank[a.Channel], channelRank[b.Channel]
		if ca != cb {
			return ca < cb
		}
		if a.Category != b.Category {
			return a.Category < b.Category
		}
		return a.ID < b.ID
	})
	landing := Landing{Suggested: -1}
	for _, c := range collections {
		landing.Options = append(landing.Options, LandingOption{
			CollectionID: c.ID,
			Title:        c.Title,
			Layer:        c.Layer,
			Channel:      c.Channel,
			Category:     c.Category,
		})
	}
	for i, c := range collections {
		if c.Default {
			landing.Suggested = i
			return landing, nil
		}
	}
	category := catalog.CategoryOf(module)
	zh := categoryTitle(category)
	for i, c := range collections {
		if matchesCategory(c, category, zh) {
			landing.Suggested = i
			return landing, nil
		}
	}
	landing.Suggested = -1
	landing.NewTitle = zh
	if landing.NewTitle == "" {
		landing.NewTitle = category
	}
	landing.NewChannel = catalog.ChannelOf(module)
	landing.NewCategory = category
	return landing, nil
}

func layerRank(layer, preferred Layer) int {
	if layer == preferred {
		return 0
	}
	if layer == Shared {
		return 2
	}
	return 1
}

func matchesCategory(c *Collection, category, chinese string) bool {
	if category == "" {
		return false
	}
	cat := strings.ToLower(category)
	candidates := []string{
		strings.ToLower(c.Category),
		strings.ToLower(c.Title),
		strings.ToLower(fileBase(c.File)),
		strings.ToLower(strings.TrimPrefix(c.Define, "%")),
		strings.ToLower(c.Channel + "/" + c.Category),
	}
	for _, label := range c.Groups {
		candidates = append(candidates, strings.ToLower(label.Label))
	}
	tokens := []string{cat}
	if chinese != "" {
		tokens = append(tokens, strings.ToLower(chinese))
	}
	for _, candidate := range candidates {
		if candidate == "" {
			continue
		}
		for _, token := range tokens {
			if containsCategoryToken(candidate, token) {
				return true
			}
		}
	}
	return false
}

func containsCategoryToken(candidate, token string) bool {
	if candidate == "" || token == "" {
		return false
	}
	if candidate == token {
		return true
	}
	if !asciiText(token) {
		return strings.Contains(candidate, token)
	}
	for from := 0; from < len(candidate); {
		pos := strings.Index(candidate[from:], token)
		if pos < 0 {
			return false
		}
		start := from + pos
		end := start + len(token)
		if categoryBoundary(candidate, start-1) && categoryBoundary(candidate, end) {
			return true
		}
		from = start + 1
	}
	return false
}

func asciiText(s string) bool {
	for _, r := range s {
		if r > 127 {
			return false
		}
	}
	return true
}

func categoryBoundary(s string, i int) bool {
	if i < 0 || i >= len(s) {
		return true
	}
	c := s[i]
	return !((c >= 'a' && c <= 'z') || (c >= '0' && c <= '9'))
}

func (m *Model) createCollection(layer Layer, kind Kind, channel, category, title, module string) (Change, string, error) {
	changes, id, err := m.createCollectionChanges(layer, kind, channel, category, title, module)
	if err != nil {
		return Change{}, "", err
	}
	for _, change := range changes {
		if change.Old == nil {
			return change, id, nil
		}
	}
	if len(changes) > 0 {
		return changes[0], id, nil
	}
	return Change{}, id, fmt.Errorf("新建集合没有产生改动: %w", errs.ErrValidation)
}

func relativeLoadPath(from, target string) string {
	dir := filepath.Dir(filepath.FromSlash(from))
	rel, err := filepath.Rel(dir, filepath.FromSlash(target))
	if err != nil {
		return filepath.ToSlash(target)
	}
	return filepath.ToSlash(rel)
}

func ensureLoad(data []byte, rel string) ([]byte, error) {
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, err
	}
	var lastLoad *sexp.Node
	var firstDefine *sexp.Node
	loadText := "(load " + sexp.QuoteString(rel) + ")"
	for _, form := range src.Root.Forms() {
		if target, ok := loadTarget(form); ok {
			if target == rel {
				return data, nil
			}
			lastLoad = form
		}
		if _, ok := defineName(form); ok && firstDefine == nil {
			firstDefine = form
		}
	}
	if lastLoad != nil {
		if i := bytes.IndexByte(data[lastLoad.End:], '\n'); i >= 0 {
			return sexp.Insert(data, lastLoad.End+i, []byte("\n"+loadText)), nil
		}
		return sexp.Insert(data, lastLoad.End, []byte("\n"+loadText)), nil
	}
	if firstDefine != nil {
		return sexp.Insert(data, firstDefine.Start, []byte(loadText+"\n\n")), nil
	}
	if len(data) == 0 || data[len(data)-1] == '\n' {
		return append(append([]byte(nil), data...), []byte(loadText+"\n")...), nil
	}
	return append(append([]byte(nil), data...), []byte("\n"+loadText+"\n")...), nil
}
