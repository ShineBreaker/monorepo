// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"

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
	root, err := os.OpenRoot(repo.Root)
	if errors.Is(err, os.ErrNotExist) {
		return nil, fmt.Errorf("%s: %w", repo.Root, errs.ErrNotFound)
	}
	if err != nil {
		return nil, err
	}
	defer root.Close()
	if err := m.loadTree(root, repo.Entry); err != nil {
		var syntax *sexp.ParseError
		if !errors.As(err, &syntax) {
			return nil, err
		}
		m.Issues = append(m.Issues, issueOf(repo.Entry, err))
	}
	if repo.HomeEntry != "" {
		if err := m.loadTree(root, repo.HomeEntry); err != nil {
			m.Issues = append(m.Issues, issueOf(repo.HomeEntry, err))
		}
	}
	if repo.Channels != "" && m.Files[repo.Channels] == nil {
		f, err := readFile(root, repo.Channels)
		if err != nil {
			m.Issues = append(m.Issues, issueOf(repo.Channels, err))
		} else {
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
	loadDescriptorReferencedFiles(m, root, descriptors)
	infer(m, descriptors)
	resolveMachineRefs(m)
	m.Issues = append(m.Issues, gitignoreIssue(repo)...)
	return m, nil
}

// loadDescriptorReferencedFiles reads the files a descriptor points at that
// the entry walk could not reach, because their path is computed from a
// value the model cannot fold. The entry walk already folds the machine
// selector's (string-append … %machine-id ".scm"); this stays as the
// fallback for a descriptor that names a file no (load …) form reaches.
// A file that cannot be read stays out; applying the descriptor then reports
// the missing collection or field as an issue.
func loadDescriptorReferencedFiles(m *Model, root *os.Root, descriptors []*descriptor) {
	for _, d := range descriptors {
		for _, dc := range d.Collections {
			if dc.File != "" {
				_ = m.loadTree(root, filepath.Clean(dc.File))
			}
		}
		for _, ds := range d.Settings {
			if ds.File != "" {
				_ = m.loadTree(root, filepath.Clean(ds.File))
			}
		}
	}
}

// loadTree records a file once, before following its load forms. Cyclic
// load graphs terminate at the first already-recorded path.
func (m *Model) loadTree(root *os.Root, rel string) error {
	if m.Files[rel] != nil {
		return nil
	}
	f, err := readFile(root, rel)
	if err != nil {
		return err
	}
	m.Files[rel] = f
	m.LoadOrder = append(m.LoadOrder, rel)
	src := f.Src
	baseDir := filepath.Dir(m.Repo.Abs(rel))
	for _, form := range src.Root.Forms() {
		target, ok := loadTarget(form)
		if !ok {
			target, ok = m.loadFoldTarget(rel, form)
		}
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
		if err := m.loadTree(root, childRel); err != nil {
			m.Issues = append(m.Issues, issueOf(childRel, err))
		}
	}
	return nil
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

// loadFoldTarget resolves the computed path of a (load …) form the
// repository builds from literals, as the machine selector does:
//
//	(load (string-append (dirname (current-filename))
//	                     "/machines/" %machine-id ".scm"))
//
// Every part must fold: string literals, (string-append …),
// (dirname (current-filename)), (current-filename) and a symbol naming a
// top-level (define NAME "literal") in the file being loaded or in a file
// already loaded. When any part does not fold the form is left alone: the
// model does not guess a path.
func (m *Model) loadFoldTarget(rel string, form *sexp.Node) (string, bool) {
	if form == nil || form.Kind != sexp.List || form.Head() != "load" {
		return "", false
	}
	forms := form.Forms()
	if len(forms) != 2 {
		return "", false
	}
	path, ok := m.foldPathExpr(rel, forms[1])
	if !ok || path == "" {
		return "", false
	}
	if !filepath.IsAbs(path) {
		path = filepath.Join(filepath.Dir(m.Repo.Abs(rel)), filepath.FromSlash(path))
	}
	return filepath.Clean(path), true
}

// foldPathExpr is the constant folding of loadFoldTarget: the path text an
// expression stands for, false when it is not a literal path expression.
func (m *Model) foldPathExpr(rel string, n *sexp.Node) (string, bool) {
	switch n.Kind {
	case sexp.String:
		return n.Value()
	case sexp.Symbol:
		return m.literalDefine(rel, n.Text)
	}
	if n.Kind != sexp.List {
		return "", false
	}
	forms := n.Forms()
	if len(forms) == 0 || forms[0].Kind != sexp.Symbol {
		return "", false
	}
	switch forms[0].Text {
	case "string-append":
		var b strings.Builder
		for _, arg := range forms[1:] {
			part, ok := m.foldPathExpr(rel, arg)
			if !ok {
				return "", false
			}
			b.WriteString(part)
		}
		return b.String(), true
	case "current-filename":
		if len(forms) != 1 {
			return "", false
		}
		return filepath.Join(m.Repo.Root, filepath.FromSlash(rel)), true
	case "dirname":
		if len(forms) != 2 {
			return "", false
		}
		part, ok := m.foldPathExpr(rel, forms[1])
		if !ok {
			return "", false
		}
		return filepath.Dir(part), true
	}
	return "", false
}

// literalDefine looks up (define NAME "literal") in the file being loaded
// first, then in the files already loaded. Other define values do not fold.
func (m *Model) literalDefine(rel, name string) (string, bool) {
	if name == "" {
		return "", false
	}
	lookup := func(f *File) (string, bool) {
		if f == nil || f.Src == nil {
			return "", false
		}
		for _, form := range f.Src.Root.Forms() {
			got, ok := form.DefineName()
			if !ok || got != name {
				continue
			}
			value := valueOf(form)
			if value == nil || value.Kind != sexp.String {
				continue
			}
			return value.Value()
		}
		return "", false
	}
	if v, ok := lookup(m.Files[rel]); ok {
		return v, true
	}
	for _, other := range m.LoadOrder {
		if other == rel {
			continue
		}
		if v, ok := lookup(m.Files[other]); ok {
			return v, true
		}
	}
	return "", false
}

func infer(m *Model, descriptors []*descriptor) {
	envs := findEnvironments(m)
	indexDefines(m)
	inferCollections(m, envs)
	inferChannels(m)
	applyDescriptorCollections(m, descriptors)
	attachMachineArchives(m, descriptors)
	assignLayers(m, envs)
	markEnvironmentAssemblies(m)
	markAssemblyCoverage(m)
	markServiceCoverage(m)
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
			env := environmentForm(rel, form)
			if env == nil {
				continue
			}
			if env.layer == Home && rel == m.Repo.HomeEntry && homeEntryEnv == nil {
				homeEntryEnv = env
			}
			envs = append(envs, env)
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

// environmentForm recognizes direct records and top-level definitions.
func environmentForm(file string, form *sexp.Node) *environment {
	value := form
	name, defined := form.DefineName()
	if defined {
		value = valueOf(form)
	}
	var layer Layer
	switch value.Head() {
	case "operating-system":
		layer = System
	case "home-environment":
		layer = Home
	default:
		return nil
	}
	env := &environment{file: file, envNode: value, layer: layer, define: name}
	if defined {
		env.defineNode = form
	}
	return env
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

func issueOf(rel string, err error) Issue {
	issue := Issue{File: rel}
	if err == nil {
		return issue
	}
	var syntax *sexp.ParseError
	if errors.As(err, &syntax) {
		issue.Line, issue.Col, issue.Message = syntax.Line, syntax.Col, syntax.Message
	} else {
		issue.Message = err.Error()
	}
	return issue
}
