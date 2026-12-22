// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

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

func loadWithCache(repo *Repo, prev, preloaded map[string]*File) (*Model, error) {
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
	// loadLinked collects the files a literal or folded (load …) edge
	// reaches: they keep the shared legacy environment, while files the
	// module system alone reaches answer to their export clauses.
	loadLinked := make(map[string]bool)
	if err := m.loadTreeCached(root, repo.Entry, loadLinked, prev, preloaded); err != nil {
		var syntax *sexp.ParseError
		if !errors.As(err, &syntax) {
			return nil, err
		}
		m.Issues = append(m.Issues, issueOf(repo.Entry, err))
	}
	if repo.HomeEntry != "" {
		if err := m.loadTreeCached(root, repo.HomeEntry, loadLinked, prev, preloaded); err != nil {
			m.Issues = append(m.Issues, issueOf(repo.HomeEntry, err))
		}
	}
	if repo.Channels != "" && m.Files[repo.Channels] == nil {
		f, err := readFileCached(root, repo.Channels, prev, preloaded)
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
	loadDescriptorReferencedFilesCached(m, root, descriptors, loadLinked, prev, preloaded)
	infer(m, descriptors, loadLinked)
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
func loadDescriptorReferencedFilesCached(m *Model, root *os.Root, descriptors []*descriptor, loadLinked map[string]bool, prev, preloaded map[string]*File) {
	load := func(file string) {
		if file != "" {
			rel := filepath.Clean(file)
			// A descriptor-named file is a machine or collection file the
			// config loads at runtime; it joins the shared environment
			// like any (load …) edge target.
			loadLinked[rel] = true
			if m.Files[rel] == nil {
				_ = m.loadTreeCached(root, rel, loadLinked, prev, preloaded)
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
	root       *os.Root
	model      *Model
	literals   map[string]string
	active     map[string]bool
	revision   int
	stableAt   map[string]int
	loadLinked map[string]bool
	prev       map[string]*File
	preloaded  map[string]*File
}

func (m *Model) loadTreeCached(root *os.Root, rel string, loadLinked map[string]bool, prev, preloaded map[string]*File) error {
	w := loadWalk{
		root:       root,
		model:      m,
		literals:   make(map[string]string),
		active:     make(map[string]bool),
		stableAt:   make(map[string]int),
		loadLinked: loadLinked,
		revision:   1,
		prev:       prev,
		preloaded:  preloaded,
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
		f, err = readFileCached(w.root, rel, w.prev, w.preloaded)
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
		for _, ref := range moduleRefsOf(form) {
			childRel, rootDir, ok := w.resolveModuleFile(ref.path)
			if !ok {
				// Modules the search roots do not provide live in Guix
				// or the channels; importing them is not an issue.
				continue
			}
			w.recordLoadPath(rootDir)
			if err := w.visit(childRel); err != nil {
				m.Issues = append(m.Issues, issueOf(childRel, err))
			}
		}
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
		w.loadLinked[childRel] = true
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

// --- local module discovery
//
// A repository can expose modules through the module system instead of
// (load …) edges: top-level (use-modules …) forms and the #:use-module
// and #:autoload clauses of a define-module form reference modules by
// name, and the name maps to a file under one of the search roots.

// validModulePath rejects module names whose segments could escape or
// confuse the file mapping.
func validModulePath(path []string) bool {
	if len(path) == 0 {
		return false
	}
	for _, seg := range path {
		if seg == "" || seg == "." || seg == ".." || strings.ContainsAny(seg, `/\`) {
			return false
		}
	}
	return true
}

// moduleNameOf reads a bare module name list like (gnu services).
func moduleNameOf(n *sexp.Node) []string {
	if n == nil || n.Kind != sexp.List || n.Prefix != "" {
		return nil
	}
	var out []string
	for _, part := range n.Forms() {
		if part.Kind != sexp.Symbol && part.Kind != sexp.Number {
			return nil
		}
		out = append(out, part.Text)
	}
	return out
}

// symbolNodesOf returns the symbol elements of a list node, unwrapping a
// quote the way Guile readers write literal binding lists.
func symbolNodesOf(n *sexp.Node) []*sexp.Node {
	n = unwrapList(n)
	if n == nil || n.Kind != sexp.List {
		return nil
	}
	var out []*sexp.Node
	for _, item := range n.Forms() {
		if item.Kind == sexp.Symbol {
			out = append(out, item)
		}
	}
	return out
}

// moduleUse is one import clause: the module path plus the constraint
// keywords of its spec. sel, hide and auto keep the entry nodes because
// renaming a binding rewrites them; with renamer set the import renames
// every binding through a procedure the model cannot evaluate, so no
// resolution happens through it.
type moduleUse struct {
	path []string
	sel  []*sexp.Node
	hide []*sexp.Node
	auto []*sexp.Node
	// segs are the module name segment nodes; they name the module and
	// never count as symbol references or rename targets.
	segs       []*sexp.Node
	prefix     string
	prefixNode *sexp.Node
	renamer    bool
	node       *sexp.Node
}

// parseModuleSpec reads one module spec: either a bare name list
// (gnu services) or a spec whose first element is the name list,
// ((gnu services) #:select (x)). Options trailing a bare name list are
// tolerated the same way importsOf reads them.
func parseModuleSpec(n *sexp.Node) *moduleUse {
	if n == nil || n.Kind != sexp.List || n.Prefix != "" {
		return nil
	}
	parts := n.Forms()
	if len(parts) == 0 {
		return nil
	}
	use := &moduleUse{node: n}
	var scan []*sexp.Node
	if parts[0].Kind == sexp.List {
		use.path = moduleNameOf(parts[0])
		use.segs = parts[0].Forms()
		scan = parts[1:]
	} else {
		var rest int
		for i, part := range parts {
			if strings.HasPrefix(part.Text, "#:") {
				rest = i
				break
			}
			if part.Kind != sexp.Symbol && part.Kind != sexp.Number {
				return nil
			}
			use.path = append(use.path, part.Text)
			use.segs = append(use.segs, part)
			rest = i + 1
		}
		scan = parts[rest:]
	}
	if !validModulePath(use.path) {
		return nil
	}
	for i := 0; i+1 < len(scan); i += 2 {
		if scan[i].Kind != sexp.Symbol || !strings.HasPrefix(scan[i].Text, "#:") {
			continue
		}
		switch scan[i].Text {
		case "#:select":
			use.sel = append(use.sel, symbolNodesOf(scan[i+1])...)
		case "#:hide":
			use.hide = append(use.hide, symbolNodesOf(scan[i+1])...)
		case "#:prefix":
			if scan[i+1].Kind == sexp.Symbol {
				use.prefix = scan[i+1].Text
				use.prefixNode = scan[i+1]
			}
		case "#:renamer":
			use.renamer = true
		}
	}
	return use
}

// moduleRefsOf collects the module references of one top-level form: the
// specs of a use-modules form (including the use-service-modules family
// shorthands) and the #:use-module and #:autoload clauses of a
// define-module form. Nested use-modules forms are expressions the file
// walk does not interpret.
func moduleRefsOf(form *sexp.Node) []*moduleUse {
	forms := form.Forms()
	if len(forms) == 0 {
		return nil
	}
	var uses []*moduleUse
	switch head := forms[0].Text; {
	case head == "use-modules":
		for _, item := range forms[1:] {
			if use := parseModuleSpec(item); use != nil {
				uses = append(uses, use)
			}
		}
	case moduleFamily(head) != "":
		for _, item := range forms[1:] {
			if item.Kind != sexp.Symbol || strings.HasPrefix(item.Text, "#:") {
				continue
			}
			uses = append(uses, &moduleUse{path: []string{"gnu", moduleFamily(head), item.Text}, segs: []*sexp.Node{item}, node: item})
		}
	case head == "define-module":
		for i := 1; i+1 < len(forms); i++ {
			if forms[i].Kind != sexp.Symbol || !strings.HasPrefix(forms[i].Text, "#:") {
				continue
			}
			switch forms[i].Text {
			case "#:use-module":
				if use := parseModuleSpec(forms[i+1]); use != nil {
					uses = append(uses, use)
				}
			case "#:autoload":
				path := moduleNameOf(forms[i+1])
				if !validModulePath(path) {
					continue
				}
				use := &moduleUse{path: path, node: forms[i+1], segs: forms[i+1].Forms()}
				if i+2 < len(forms) {
					use.auto = symbolNodesOf(forms[i+2])
				}
				uses = append(uses, use)
			}
		}
	}
	return uses
}

// moduleSearchRoots are the POSIX-relative directories module names
// resolve against: the declared load paths when the manifest or host
// declares any, otherwise the repository root and the conventional
// modules directory.
func moduleSearchRoots(m *Model) []string {
	if len(m.Repo.LoadPaths) > 0 {
		return m.Repo.LoadPaths
	}
	return []string{".", "modules"}
}

// recordLoadPath remembers a search root that provided a module file,
// in first-hit order without duplicates.
func (w *loadWalk) recordLoadPath(rootDir string) {
	m := w.model
	for _, existing := range m.DetectedLoadPaths {
		if existing == rootDir {
			return
		}
	}
	m.DetectedLoadPaths = append(m.DetectedLoadPaths, rootDir)
}

// resolveModuleFile maps a module name to a repository file under the
// first search root that has it. The cleaned path cannot escape the
// repository because every segment is validated and os.Root rejects
// what slips through.
func (w *loadWalk) resolveModuleFile(path []string) (rel, rootDir string, ok bool) {
	if !validModulePath(path) {
		return "", "", false
	}
	name := strings.Join(append([]string(nil), path...), "/") + ".scm"
	for _, root := range moduleSearchRoots(w.model) {
		root = filepath.ToSlash(filepath.Clean(root))
		if root == ".." || strings.HasPrefix(root, "../") {
			continue
		}
		candidate := name
		if root != "." {
			candidate = root + "/" + name
		}
		candidate = filepath.ToSlash(filepath.Clean(candidate))
		if candidate == ".." || strings.HasPrefix(candidate, "../") {
			continue
		}
		info, err := w.root.Stat(candidate)
		if err != nil || !info.Mode().IsRegular() {
			continue
		}
		return candidate, root, true
	}
	return "", "", false
}

func infer(m *Model, descriptors []*descriptor, loadLinked map[string]bool) {
	indexDefines(m, loadLinked)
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

func (m *Model) reread() error {
	if m == nil || m.Repo == nil {
		return fmt.Errorf("模型没有仓库: %w", errs.ErrValidation)
	}
	loaded, err := loadWithCache(m.Repo, m.Files, nil)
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
