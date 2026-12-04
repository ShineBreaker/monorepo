// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"crypto/sha256"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"strconv"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

type environment struct {
	file       string
	define     string
	defineNode *sexp.Node
	envNode    *sexp.Node
	layer      Layer
}

func load(repo *Repo) (*Model, error) {
	if repo == nil {
		return nil, fmt.Errorf("仓库为空: %w", errs.ErrValidation)
	}
	m := &Model{
		Repo:  repo,
		Files: make(map[string]*File),
	}
	if err := loadEntry(m); err != nil {
		return nil, err
	}
	if repo.HomeEntry != "" {
		loadExtraEntry(m, repo.HomeEntry)
	}
	if repo.Channels != "" {
		if f, err := readFile(repo.Abs(repo.Channels)); err != nil {
			m.Issues = append(m.Issues, issueOf(repo.Channels, err))
		} else {
			f.Path = repo.Channels
			m.Files[repo.Channels] = f
		}
	}
	var descriptors []*descriptor
	if repo.DescriptorDir != "" {
		var issues []Issue
		var err error
		descriptors, issues, err = loadDescriptorFiles(repo.Abs(repo.DescriptorDir))
		if err != nil {
			m.Issues = append(m.Issues, Issue{File: repo.DescriptorDir, Message: err.Error()})
		} else {
			m.Issues = append(m.Issues, issues...)
			for _, d := range descriptors {
				m.Modules = append(m.Modules, d.Module)
			}
		}
	}
	loadDescriptorReferencedFiles(m, descriptors)
	infer(m, descriptors)
	m.Issues = append(m.Issues, gitignoreIssue(repo)...)
	return m, nil
}

// loadDescriptorReferencedFiles reads the files a descriptor points at that the
// entry walk could not reach, because the entry loads them through a computed
// path. The machine selector is the case this exists for: the entry runs
// (load (string-append … %machine-id ".scm")), which is not a literal, yet the
// key-value table must be in the model for the machines section to edit it.
// A file that cannot be read stays out; applying the descriptor then reports the
// missing collection or field as an issue.
func loadDescriptorReferencedFiles(m *Model, descriptors []*descriptor) {
	for _, d := range descriptors {
		for _, dc := range d.Collections {
			loadDescriptorFile(m, dc.File)
		}
		for _, ds := range d.Settings {
			loadDescriptorFile(m, ds.File)
		}
	}
}

func loadDescriptorFile(m *Model, rel string) {
	if rel == "" {
		return
	}
	rel = filepath.ToSlash(filepath.Clean(rel))
	if _, ok := m.Files[rel]; ok {
		return
	}
	f, err := readFile(m.Repo.Abs(rel))
	if err != nil {
		return
	}
	f.Path = rel
	m.Files[rel] = f
	m.LoadOrder = append(m.LoadOrder, rel)
	if f.Src != nil {
		loadChildren(m, rel, f.Src)
	}
}

func loadExtraEntry(m *Model, rel string) {
	if _, ok := m.Files[rel]; ok {
		return
	}
	path := m.Repo.Abs(rel)
	data, err := os.ReadFile(path)
	if err != nil {
		m.Issues = append(m.Issues, issueOf(rel, err))
		return
	}
	src, err := sexp.Parse(data)
	if err != nil {
		m.Issues = append(m.Issues, issueOf(rel, err))
		return
	}
	info, err := os.Stat(path)
	if err != nil {
		m.Issues = append(m.Issues, issueOf(rel, err))
		return
	}
	m.Files[rel] = &File{
		Path:    rel,
		Data:    data,
		SHA256:  sha256.Sum256(data),
		ModTime: info.ModTime(),
		Src:     src,
	}
	m.LoadOrder = append(m.LoadOrder, rel)
	loadChildren(m, rel, src)
}

func loadEntry(m *Model) error {
	rel := m.Repo.Entry
	path := m.Repo.Abs(rel)
	data, err := os.ReadFile(path)
	if err != nil {
		if os.IsNotExist(err) {
			return fmt.Errorf("%s: %w", path, errs.ErrNotFound)
		}
		return err
	}
	src, err := sexp.Parse(data)
	if err != nil {
		m.Issues = append(m.Issues, issueOf(rel, err))
		return nil
	}
	info, err := os.Stat(path)
	if err != nil {
		return err
	}
	m.Files[rel] = &File{
		Path:    rel,
		Data:    data,
		SHA256:  sha256.Sum256(data),
		ModTime: info.ModTime(),
		Src:     src,
	}
	m.LoadOrder = append(m.LoadOrder, rel)
	loadChildren(m, rel, src)
	return nil
}

// loadChildren follows top-level (load "literal") forms and recurses.
// LoadOrder is a pre-order walk. A file already loaded is not loaded
// twice; a missing file becomes an Issue.
func loadChildren(m *Model, rel string, src *sexp.Source) {
	baseDir := filepath.Dir(m.Repo.Abs(rel))
	for _, form := range src.Root.Forms() {
		target, ok := loadTarget(form)
		if !ok {
			continue
		}
		path := target
		if !filepath.IsAbs(path) {
			path = filepath.Join(baseDir, filepath.FromSlash(target))
		}
		path = filepath.Clean(path)
		childRel, err := relativePath(m.Repo.Root, path)
		if err != nil {
			line, col := src.LineCol(form.Start)
			m.Issues = append(m.Issues, Issue{File: rel, Line: line, Col: col, Message: err.Error()})
			continue
		}
		if _, ok := m.Files[childRel]; ok {
			continue
		}
		f, err := readFile(path)
		if err != nil {
			m.Issues = append(m.Issues, issueOf(childRel, err))
			continue
		}
		f.Path = childRel
		m.Files[childRel] = f
		m.LoadOrder = append(m.LoadOrder, childRel)
		loadChildren(m, childRel, f.Src)
	}
}

func loadTarget(form *sexp.Node) (string, bool) {
	if form == nil || form.Kind != sexp.List || form.Head() != "load" {
		return "", false
	}
	forms := form.Forms()
	if len(forms) != 2 || forms[1].Kind != sexp.String {
		return "", false
	}
	value, ok := forms[1].Value()
	if !ok || value == "" {
		return "", false
	}
	return value, true
}

func infer(m *Model, descriptors []*descriptor) {
	envs := findEnvironments(m)
	indexDefines(m)
	inferCollections(m, envs)
	inferChannels(m)
	applyDescriptorCollections(m, descriptors)
	assignLayers(m, envs)
	markInline(m, envs)
	markBase(m, envs)
	inferFields(m, envs)
	applyDescriptorSettings(m, descriptors)
	inferToggles(m, envs)
	applyDescriptorToggles(m, descriptors)
	inferImports(m)
}

func findEnvironments(m *Model) []*environment {
	var envs []*environment
	var homeEntryEnv *environment
	for _, rel := range m.LoadOrder {
		f := m.Files[rel]
		if f == nil || f.Src == nil {
			continue
		}
		for _, form := range f.Src.Root.Forms() {
			if name, ok := defineName(form); ok {
				value := valueOf(form)
				switch value.Head() {
				case "operating-system":
					envs = append(envs, &environment{file: rel, define: name, defineNode: form, envNode: value, layer: System})
				case "home-environment":
					env := &environment{file: rel, define: name, defineNode: form, envNode: value, layer: Home}
					if rel == m.Repo.HomeEntry && homeEntryEnv == nil {
						homeEntryEnv = env
					}
					envs = append(envs, env)
				}
				continue
			}
			if form.Head() == "operating-system" {
				envs = append(envs, &environment{file: rel, envNode: form, layer: System})
			} else if form.Head() == "home-environment" {
				env := &environment{file: rel, envNode: form, layer: Home}
				if rel == m.Repo.HomeEntry && homeEntryEnv == nil {
					homeEntryEnv = env
				}
				envs = append(envs, env)
			}
		}
	}
	// Put the dedicated home entry first among the home environments.
	if homeEntryEnv != nil {
		out := make([]*environment, 0, len(envs))
		out = append(out, homeEntryEnv)
		for _, env := range envs {
			if env != homeEntryEnv {
				out = append(out, env)
			}
		}
		envs = out
	}
	return envs
}

func defineName(n *sexp.Node) (string, bool) {
	if n == nil || n.Kind != sexp.List {
		return "", false
	}
	switch n.Head() {
	case "define", "define*", "define-public", "define-syntax":
	default:
		return "", false
	}
	forms := n.Forms()
	if len(forms) < 2 {
		return "", false
	}
	target := forms[1]
	if target.Kind == sexp.Symbol {
		return target.Text, true
	}
	if target.Kind == sexp.List {
		head := target.Forms()
		if len(head) > 0 && head[0].Kind == sexp.Symbol {
			return head[0].Text, true
		}
	}
	return "", false
}

func environmentField(env *environment, head string) *sexp.Node {
	if env == nil || env.envNode == nil {
		return nil
	}
	return env.envNode.Find(head)
}

func fieldValue(form *sexp.Node) *sexp.Node {
	if form == nil {
		return nil
	}
	forms := form.Forms()
	if len(forms) < 2 {
		return nil
	}
	return forms[1]
}

func (m *Model) hasHome() bool {
	for _, env := range m.environments() {
		if env.layer == Home {
			return true
		}
	}
	return false
}

func (m *Model) environments() []*environment {
	return findEnvironments(m)
}

func (m *Model) environment(layer Layer) *environment {
	for _, env := range m.environments() {
		if env.layer == layer {
			return env
		}
	}
	return nil
}

func (m *Model) reread(path string) error {
	if m == nil || m.Repo == nil {
		return fmt.Errorf("模型没有仓库: %w", errs.ErrValidation)
	}
	loaded, err := load(m.Repo)
	if err != nil {
		return err
	}
	*m = *loaded
	return nil
}

func (m *Model) collectionIndex(id string) int {
	for i := range m.Collections {
		if m.Collections[i].ID == id {
			return i
		}
	}
	return -1
}

func (m *Model) fieldIndex(id string) int {
	for i := range m.Fields {
		if m.Fields[i].ID == id {
			return i
		}
	}
	return -1
}

func (m *Model) toggleIndex(id string) int {
	for i := range m.Toggles {
		if m.Toggles[i].ID == id {
			return i
		}
	}
	return -1
}

func (m *Model) channelIndex(name string) int {
	for i := range m.Channels {
		if m.Channels[i].Name == name {
			return i
		}
	}
	return -1
}

var posError = regexp.MustCompile(`^第 (\d+) 行第 (\d+) 列: (.*)$`)

func issueOf(rel string, err error) Issue {
	if err == nil {
		return Issue{File: rel}
	}
	m := posError.FindStringSubmatch(err.Error())
	if m == nil {
		return Issue{File: rel, Message: err.Error()}
	}
	line, _ := strconv.Atoi(m[1])
	col, _ := strconv.Atoi(m[2])
	return Issue{File: rel, Line: line, Col: col, Message: m[3]}
}
