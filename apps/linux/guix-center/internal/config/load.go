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
	"github.com/shinebreaker/guix-center/internal/guixstate"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

type environment struct {
	file       string
	define     string
	defineNode *sexp.Node
	envNode    *sexp.Node
	layer      Layer
	embedded   bool
	parentSym  string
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
	if repo.Lock != "" {
		data, err := root.ReadFile(repo.Lock)
		if err == nil {
			m.LockedChannels, err = guixstate.ParseChannelLock(data)
		}
		if err != nil {
			m.Issues = append(m.Issues, issueOf(repo.Lock, err))
		}
	}
	var descriptors []*descriptor
	if repo.DescriptorDir != "" {
		var issues []Issue
		var err error
		descriptors, issues, err = readDescriptors(root, repo.DescriptorDir)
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
	m.Issues = append(m.Issues, m.assetIssues()...)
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
	load := func(file string) {
		if file != "" {
			rel := filepath.Clean(file)
			if m.Files[rel] == nil {
				_ = m.loadTree(root, rel)
			}
		}
	}
	for _, d := range descriptors {
		for _, dc := range d.Collections {
			load(dc.File)
		}
		for _, ds := range d.Settings {
			load(ds.File)
		}
	}
}

// Each entry has its own Guile environment. Only literal string bindings
// encountered on its load walk can contribute to a computed path.
type loadWalk struct {
	root     *os.Root
	model    *Model
	literals map[string]string
	active   map[string]bool
	revision int
	stableAt map[string]int
}

func (m *Model) loadTree(root *os.Root, rel string) error {
	w := loadWalk{
		root:     root,
		model:    m,
		literals: make(map[string]string),
		active:   make(map[string]bool),
		stableAt: make(map[string]int),
		revision: 1,
	}
	return w.visit(rel)
}

func (w *loadWalk) visit(rel string) error {
	if w.active[rel] || w.stableAt[rel] == w.revision {
		return nil
	}
	m := w.model
	f := m.Files[rel]
	if f == nil {
		var err error
		f, err = readFile(w.root, rel)
		if err != nil {
			return err
		}
		m.Files[rel] = f
		m.LoadOrder = append(m.LoadOrder, rel)
	}
	w.active[rel] = true
	defer delete(w.active, rel)
	start := w.revision
	src := f.Src
	abs := m.Repo.Abs(rel)
	baseDir := filepath.Dir(abs)
	for _, form := range src.Root.Forms() {
		arg := form.SingleArgument("load")
		if arg == nil {
			w.bind(form)
			continue
		}
		target, ok := w.foldPathExpr(abs, arg)
		if !ok || target == "" {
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
		if err := w.visit(childRel); err != nil {
			m.Issues = append(m.Issues, issueOf(childRel, err))
		}
	}
	// Repeated imports with unchanged bindings have no further effect.
	if w.revision == start {
		w.stableAt[rel] = start
	}
	return nil
}

func (w *loadWalk) bind(form *sexp.Node) {
	name, value := form.VariableDefinition()
	var key string
	switch {
	case name != nil:
		key = name.Text
	case form.IsList("set!") && form.Prefix == "":
		forms := form.Forms()
		if len(forms) != 3 || forms[1].Kind != sexp.Symbol {
			return
		}
		key, value = forms[1].Text, forms[2]
	default:
		// Redefining a known variable as a procedure or syntax shadows its literal.
		key, _ = form.DefineName()
		if key == "" {
			return
		}
	}
	old, had := w.literals[key]
	if value, literal := value.Value(); literal {
		if !had || old != value {
			w.literals[key] = value
			w.revision++
		}
	} else if had {
		delete(w.literals, key)
		w.revision++
	}
}

// foldPathExpr resolves a load path composed of literal strings, literal
// string definitions, current-filename, dirname and string-append.
func (w *loadWalk) foldPathExpr(abs string, n *sexp.Node) (string, bool) {
	switch n.Kind {
	case sexp.String:
		return n.Value()
	case sexp.Symbol:
		value, ok := w.literals[n.Text]
		return value, ok
	}
	if n.Kind != sexp.List || n.Prefix != "" {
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
			part, ok := w.foldPathExpr(abs, arg)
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
		return abs, true
	case "dirname":
		if len(forms) != 2 {
			return "", false
		}
		part, ok := w.foldPathExpr(abs, forms[1])
		if !ok {
			return "", false
		}
		return filepath.Dir(part), true
	}
	return "", false
}

func infer(m *Model, descriptors []*descriptor) {
	indexDefines(m)
	envs := findEnvironments(m)
	inferCollections(m, envs)
	inferInheritedCollections(m, envs)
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
	inferInheritedFields(m, envs)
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
	envs = append(envs, findEmbeddedHomeEnvironments(m, envs)...)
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
	var name string
	target, expr := form.VariableDefinition()
	if target != nil {
		name, value = target.Text, expr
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
	if target != nil {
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
