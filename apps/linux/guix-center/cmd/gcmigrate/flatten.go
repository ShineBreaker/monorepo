// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package main

import (
	"bytes"
	"fmt"
	"io"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// flattenOptions is one flatten-modules invocation after argument parsing.
type flattenOptions struct {
	root        string
	entry       string   // repository-relative entry file
	home        string   // repository-relative Home entry, "" when absent
	outDir      string   // repository-relative target directory
	loadPaths   []string // repository-relative module roots, in search order
	keepModules bool     // keep (define-module …), move files only
}

// localModule is one repository .scm file reached through a module import.
type localModule struct {
	name   string   // module name, elements joined by a space: "my system hardware"
	rel    string   // current repository-relative path
	newRel string   // target path under out-dir
	deps   []string // local module names this file imports
	doc    *repoDoc
}

// flattenFile is one file the plan writes. movedTo is set when the file
// changes path; newData is the content that lands at that path.
type flattenFile struct {
	doc     *repoDoc
	newData []byte
	movedTo string
}

// pathSite is one literal (local-file …) or
// (assume-source-relative-file-name …) path whose text changes because its
// file moves.
type pathSite struct {
	file string
	line int
	old  string
	new  string
}

// flattenPlan is the complete validated transformation. Nothing touches the
// repository until apply turns it into atomic writes.
type flattenPlan struct {
	opts    flattenOptions
	modules []*localModule // topological order, dependencies first
	moves   []*localModule
	files   []*flattenFile
	sites   []pathSite
}

// flattenPlanner walks the module graph of one repository.
type flattenPlanner struct {
	opts    flattenOptions
	byName  map[string]*localModule
	byRel   map[string]*localModule
	imports map[string][]string // file rel -> local module names it imports
	roots   map[string]bool     // entry and Home entry, never moved as modules
}

func runFlattenModules(e *env, p parsed) error {
	if len(p.Positional) != 1 {
		return usagef("flatten-modules 需要一个仓库路径：gcmigrate flatten-modules <repo> [--entry config.scm] [--home home.scm] [-L DIR] [--out-dir lib] [--keep-modules] [--apply]")
	}
	opts := flattenOptions{
		entry:       p.Str("entry"),
		home:        p.Str("home"),
		outDir:      p.Str("out-dir"),
		loadPaths:   p.List("load-path"),
		keepModules: p.Given("keep-modules"),
	}
	if opts.entry == "" {
		opts.entry = "config.scm"
	}
	if opts.outDir == "" {
		opts.outDir = "lib"
	}
	if len(opts.loadPaths) == 0 {
		opts.loadPaths = []string{".", "modules"}
	}
	plan, err := planFlatten(p.Positional[0], opts)
	if err != nil {
		return err
	}
	if !p.Given("apply") {
		plan.printPreview(e.out)
		return nil
	}
	return plan.apply(e)
}

// planFlatten builds the whole transformation in memory: discovery, topology,
// target paths, define-module flattening, and relative path recomputation.
func planFlatten(repo string, opts flattenOptions) (*flattenPlan, error) {
	root, err := filepath.Abs(repo)
	if err != nil {
		return nil, err
	}
	info, err := os.Stat(root)
	if err != nil {
		return nil, err
	}
	if !info.IsDir() {
		return nil, fmt.Errorf("%s 不是目录", repo)
	}
	opts.root = root
	for i, loadPath := range opts.loadPaths {
		opts.loadPaths[i] = flattenPath(root, loadPath)
	}
	opts.outDir = flattenPath(root, opts.outDir)
	if !filepath.IsLocal(opts.outDir) {
		return nil, usagef("--out-dir 必须是仓库内路径: %s", opts.outDir)
	}
	if info, err := os.Stat(filepath.Join(root, filepath.FromSlash(opts.outDir))); err == nil && !info.IsDir() {
		return nil, fmt.Errorf("--out-dir %s 已存在且不是目录", opts.outDir)
	}

	entryRel, err := flattenRepoRel(root, opts.entry, "--entry")
	if err != nil {
		return nil, err
	}
	entryDoc, err := readFlattenDoc(root, entryRel)
	if err != nil {
		return nil, fmt.Errorf("读取入口: %w", err)
	}
	roots := []*repoDoc{entryDoc}
	rootRels := map[string]bool{entryRel: true}
	if opts.home != "" {
		homeRel, err := flattenRepoRel(root, opts.home, "--home")
		if err != nil {
			return nil, err
		}
		if homeRel == entryRel {
			return nil, usagef("--entry 与 --home 指向同一个文件: %s", homeRel)
		}
		homeDoc, err := readFlattenDoc(root, homeRel)
		if err != nil {
			return nil, fmt.Errorf("读取 Home 入口: %w", err)
		}
		roots = append(roots, homeDoc)
		rootRels[homeRel] = true
	}

	planner := &flattenPlanner{
		opts:    opts,
		byName:  map[string]*localModule{},
		byRel:   map[string]*localModule{},
		imports: map[string][]string{},
		roots:   rootRels,
	}
	if err := planner.discover(roots); err != nil {
		return nil, err
	}
	modules, err := planner.topo()
	if err != nil {
		return nil, err
	}
	if err := planner.assignTargets(modules); err != nil {
		return nil, err
	}

	// Fail-closed before anything is computed: a dynamic path cannot be
	// recomputed, so the whole run stops and lists every site to fix by hand.
	var blocked []string
	for _, doc := range roots {
		blocked = append(blocked, blockedPathSites(doc)...)
	}
	for _, mod := range modules {
		if mod.newRel != mod.rel {
			blocked = append(blocked, blockedPathSites(mod.doc)...)
		}
	}
	if len(blocked) > 0 {
		return nil, fmt.Errorf("非字面路径无法重算，fail-closed 未写入任何文件：\n  %s", strings.Join(blocked, "\n  "))
	}

	plan := &flattenPlan{opts: opts, modules: modules}
	moveMap := map[string]string{}
	for _, mod := range modules {
		if mod.newRel != mod.rel {
			plan.moves = append(plan.moves, mod)
			moveMap[mod.rel] = mod.newRel
		}
	}
	local := planner.localNameSet()

	for _, doc := range roots {
		data := doc.data
		if !opts.keepModules {
			data, err = flattenEntryContent(doc, local, planner.loadsFor(doc.rel, modules), moveMap)
			if err != nil {
				return nil, err
			}
		}
		dir := dirOf(doc.rel)
		var sites []pathSite
		data, sites, err = recomputePaths(doc, data, dir, dir)
		if err != nil {
			return nil, err
		}
		plan.sites = append(plan.sites, sites...)
		plan.files = append(plan.files, &flattenFile{doc: doc, newData: data})
	}

	for _, mod := range modules {
		data := mod.doc.data
		if !opts.keepModules {
			data, err = flattenModuleContent(mod.doc, local)
			if err != nil {
				return nil, err
			}
		}
		if mod.newRel != mod.rel {
			var sites []pathSite
			data, sites, err = recomputePaths(mod.doc, data, dirOf(mod.rel), dirOf(mod.newRel))
			if err != nil {
				return nil, err
			}
			plan.sites = append(plan.sites, sites...)
		}
		movedTo := ""
		if mod.newRel != mod.rel {
			movedTo = mod.newRel
		}
		plan.files = append(plan.files, &flattenFile{doc: mod.doc, newData: data, movedTo: movedTo})
	}
	sort.SliceStable(plan.sites, func(i, j int) bool {
		if plan.sites[i].file != plan.sites[j].file {
			return plan.sites[i].file < plan.sites[j].file
		}
		return plan.sites[i].line < plan.sites[j].line
	})
	return plan, nil
}

// discover reads every local module reachable from the roots through
// (use-modules …), (define-module … #:use-module …) and #:autoload.
func (pl *flattenPlanner) discover(roots []*repoDoc) error {
	seen := map[string]bool{}
	queue := append([]*repoDoc(nil), roots...)
	for len(queue) > 0 {
		doc := queue[0]
		queue = queue[1:]
		if seen[doc.rel] {
			continue
		}
		seen[doc.rel] = true
		for _, spec := range topLevelModuleImports(doc) {
			name, ok := moduleNameOf(spec)
			if !ok {
				continue
			}
			rel, ok := pl.resolveModule(name)
			if !ok {
				continue
			}
			if pl.roots[rel] {
				return fmt.Errorf("%s: 入口文件被当作模块 %s 导入，fail-closed", doc.rel, name)
			}
			if !slices.Contains(pl.imports[doc.rel], name) {
				pl.imports[doc.rel] = append(pl.imports[doc.rel], name)
			}
			mod, ok := pl.byName[name]
			if !ok {
				file, err := readFlattenDoc(pl.opts.root, rel)
				if err != nil {
					return err
				}
				mod = &localModule{name: name, rel: rel, doc: file}
				pl.byName[name] = mod
				pl.byRel[rel] = mod
				queue = append(queue, file)
			}
			if current := pl.byRel[doc.rel]; current != nil && !slices.Contains(current.deps, name) {
				current.deps = append(current.deps, name)
			}
		}
	}
	return nil
}

// resolveModule maps a module name to the first load path that holds it. A
// name that no load path resolves is an external module and stays untouched.
func (pl *flattenPlanner) resolveModule(name string) (string, bool) {
	file := moduleFilePath(name)
	if file == "" {
		return "", false
	}
	for _, loadPath := range pl.opts.loadPaths {
		rel := filepath.ToSlash(filepath.Clean(filepath.Join(loadPath, file)))
		if !filepath.IsLocal(rel) {
			continue
		}
		info, err := os.Stat(filepath.Join(pl.opts.root, filepath.FromSlash(rel)))
		if err == nil && info.Mode().IsRegular() {
			return rel, true
		}
	}
	return "", false
}

// topo sorts the modules by dependency, dependencies first, and picks the
// lexicographically smallest name among those ready at each step.
func (pl *flattenPlanner) topo() ([]*localModule, error) {
	indegree := make(map[string]int, len(pl.byName))
	dependents := make(map[string][]string, len(pl.byName))
	for name, mod := range pl.byName {
		indegree[name] = len(mod.deps)
		for _, dep := range mod.deps {
			dependents[dep] = append(dependents[dep], name)
		}
	}
	var ready []string
	for name, n := range indegree {
		if n == 0 {
			ready = append(ready, name)
		}
	}
	pl.sortByPath(ready)
	order := make([]*localModule, 0, len(pl.byName))
	for len(ready) > 0 {
		name := ready[0]
		ready = ready[1:]
		order = append(order, pl.byName[name])
		for _, dependent := range dependents[name] {
			indegree[dependent]--
			if indegree[dependent] == 0 {
				ready = append(ready, dependent)
				pl.sortByPath(ready)
			}
		}
	}
	if len(order) != len(pl.byName) {
		return nil, pl.cycleError(indegree)
	}
	return order, nil
}

// sortByPath orders the ready set by module file path, so a layer comes out
// in one stable lexicographic order.
func (pl *flattenPlanner) sortByPath(names []string) {
	sort.Slice(names, func(i, j int) bool {
		return pl.byName[names[i]].rel < pl.byName[names[j]].rel
	})
}

// cycleError finds one cycle among the modules Kahn could not order and
// names it by file path.
func (pl *flattenPlanner) cycleError(indegree map[string]int) error {
	remaining := map[string]bool{}
	for name, n := range indegree {
		if n > 0 {
			remaining[name] = true
		}
	}
	state := map[string]int{}
	var stack, cycle []string
	var visit func(string) bool
	visit = func(name string) bool {
		state[name] = 1
		stack = append(stack, name)
		deps := append([]string(nil), pl.byName[name].deps...)
		sort.Strings(deps)
		for _, dep := range deps {
			if !remaining[dep] {
				continue
			}
			switch state[dep] {
			case 1:
				start := slices.Index(stack, dep)
				cycle = append(append([]string(nil), stack[start:]...), dep)
				return true
			case 0:
				if visit(dep) {
					return true
				}
			}
		}
		stack = stack[:len(stack)-1]
		state[name] = 2
		return false
	}
	for _, name := range slices.Sorted(maps.Keys(remaining)) {
		if state[name] == 0 && visit(name) {
			break
		}
	}
	if len(cycle) == 0 {
		return fmt.Errorf("循环依赖：模块图无法排序（fail-closed，未写入任何文件）")
	}
	parts := make([]string, len(cycle))
	for i, name := range cycle {
		parts[i] = pl.byName[name].rel
	}
	return fmt.Errorf("循环依赖：%s（fail-closed，未写入任何文件）", strings.Join(parts, " -> "))
}

// assignTargets gives every module its path under out-dir and refuses to
// overwrite an existing file that is not the module itself.
func (pl *flattenPlanner) assignTargets(modules []*localModule) error {
	used := map[string]*localModule{}
	for _, mod := range modules {
		file := moduleFilePath(mod.name)
		if file == "" {
			return fmt.Errorf("模块 %s 无法映射为文件路径", mod.name)
		}
		target := filepath.ToSlash(filepath.Clean(filepath.Join(pl.opts.outDir, file)))
		if !filepath.IsLocal(target) {
			return fmt.Errorf("模块 %s 的目标路径越出仓库根: %s", mod.name, target)
		}
		if other, ok := used[target]; ok {
			return fmt.Errorf("模块 %s 与 %s 的目标路径相同: %s", mod.name, other.name, target)
		}
		used[target] = mod
		mod.newRel = target
	}
	for _, mod := range modules {
		if mod.newRel == mod.rel {
			continue
		}
		info, err := os.Stat(filepath.Join(pl.opts.root, filepath.FromSlash(mod.newRel)))
		if err != nil {
			if os.IsNotExist(err) {
				continue
			}
			return err
		}
		kind := "文件"
		if info.IsDir() {
			kind = "目录"
		}
		return fmt.Errorf("目标路径已存在%s，拒绝覆盖: %s", kind, mod.newRel)
	}
	return nil
}

func (pl *flattenPlanner) localNameSet() map[string]bool {
	out := make(map[string]bool, len(pl.byName))
	for name := range pl.byName {
		out[name] = true
	}
	return out
}

// loadsFor lists the load lines one root needs, in global topological order.
func (pl *flattenPlanner) loadsFor(rootRel string, modules []*localModule) []string {
	reachable := map[string]bool{}
	var visit func(string)
	visit = func(rel string) {
		for _, name := range pl.imports[rel] {
			if reachable[name] {
				continue
			}
			reachable[name] = true
			if mod := pl.byName[name]; mod != nil {
				visit(mod.rel)
			}
		}
	}
	visit(rootRel)
	var loads []string
	for _, mod := range modules {
		if reachable[mod.name] {
			loads = append(loads, mod.newRel)
		}
	}
	return loads
}

// flattenModuleContent strips the module header, rewrites define-public and
// removes local imports. Every change is a byte-range replacement.
func flattenModuleContent(doc *repoDoc, local map[string]bool) ([]byte, error) {
	header := defineModuleForm(doc.src)
	if header == nil {
		return nil, fmt.Errorf("%s: 缺少 (define-module …) 声明，无法展平（--keep-modules 可只搬迁）", doc.rel)
	}
	edits := []textEdit{defineModuleEdit(doc, header, local)}
	edits = append(edits, useModuleRemovalEdits(doc, local)...)
	edits = append(edits, definePublicEdits(doc)...)
	out, err := applyEdits(doc.data, edits)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", doc.rel, err)
	}
	if _, err := sexp.Parse(out); err != nil {
		return nil, fmt.Errorf("%s: 展平后无法解析: %w", doc.rel, err)
	}
	return out, nil
}

// flattenEntryContent removes the flattened modules from the entry's imports
// and inserts (load …) lines in topological order.
func flattenEntryContent(doc *repoDoc, local map[string]bool, loads []string, moves map[string]string) ([]byte, error) {
	data := doc.data
	var edits []textEdit
	if header := defineModuleForm(doc.src); header != nil {
		edits = append(edits, defineModuleEdit(doc, header, local))
	}
	edits = append(edits, useModuleRemovalEdits(doc, local)...)
	edits = append(edits, definePublicEdits(doc)...)
	edits = append(edits, movedLoadEdits(doc, moves)...)
	if len(edits) > 0 {
		var err error
		data, err = applyEdits(data, edits)
		if err != nil {
			return nil, fmt.Errorf("%s: %w", doc.rel, err)
		}
	}
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", doc.rel, err)
	}
	have := literalLoadPaths(src)
	var text strings.Builder
	for _, rel := range loads {
		if have[filepath.ToSlash(filepath.Clean(rel))] {
			continue
		}
		fmt.Fprintf(&text, "(load %s)\n", sexp.QuoteString(rel))
	}
	if text.Len() > 0 {
		offset := loadInsertionOffset(src, data)
		prefix := ""
		if offset > 0 && data[offset-1] != '\n' {
			prefix = "\n"
		}
		data = sexp.Insert(data, offset, []byte(prefix+text.String()))
	}
	if _, err := sexp.Parse(data); err != nil {
		return nil, fmt.Errorf("%s: 插入 load 后无法解析: %w", doc.rel, err)
	}
	return data, nil
}

// recomputePaths rewrites every literal path form whose target moves relative
// to the file's new directory.
func recomputePaths(doc *repoDoc, data []byte, oldDir, newDir string) ([]byte, []pathSite, error) {
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, nil, fmt.Errorf("%s: %w", doc.rel, err)
	}
	var edits []textEdit
	var sites []pathSite
	walkPathForms(src.Root, func(form *sexp.Node) {
		forms := form.Forms()
		if len(forms) < 2 || forms[1].Kind != sexp.String {
			return
		}
		value, ok := forms[1].Value()
		if !ok || filepath.IsAbs(value) {
			return
		}
		orig := filepath.Clean(filepath.Join(oldDir, filepath.FromSlash(value)))
		want, err := filepath.Rel(newDir, orig)
		if err != nil {
			return
		}
		want = filepath.ToSlash(want)
		if want == filepath.ToSlash(filepath.Clean(value)) {
			return
		}
		line, _ := src.LineCol(forms[1].Start)
		sites = append(sites, pathSite{file: doc.rel, line: line, old: value, new: want})
		edits = append(edits, textEdit{forms[1].Start, forms[1].End, []byte(sexp.QuoteString(want))})
	})
	if len(edits) == 0 {
		return data, sites, nil
	}
	out, err := applyEdits(data, edits)
	if err != nil {
		return nil, nil, fmt.Errorf("%s: %w", doc.rel, err)
	}
	if _, err := sexp.Parse(out); err != nil {
		return nil, nil, fmt.Errorf("%s: 路径重算后无法解析: %w", doc.rel, err)
	}
	return out, sites, nil
}

// blockedPathSites lists every path form whose argument is not a string
// literal, with the line a human has to fix.
func blockedPathSites(doc *repoDoc) []string {
	var sites []string
	walkPathForms(doc.src.Root, func(form *sexp.Node) {
		forms := form.Forms()
		if len(forms) < 2 {
			line, _ := doc.src.LineCol(form.Start)
			sites = append(sites, fmt.Sprintf("%s:%d: <<缺少参数>>", doc.rel, line))
			return
		}
		arg := forms[1]
		if arg.Kind == sexp.String {
			return
		}
		line, _ := doc.src.LineCol(arg.Start)
		sites = append(sites, fmt.Sprintf("%s:%d: %s", doc.rel, line, squash(string(doc.data[arg.Start:arg.End]))))
	})
	return sites
}

// walkPathForms visits every (local-file …) and
// (assume-source-relative-file-name …) form in the tree, including the ones
// inside gexp and quasiquote bodies. Comments and unrelated strings are never
// visited.
func walkPathForms(n *sexp.Node, visit func(*sexp.Node)) {
	switch n.Kind {
	case sexp.File, sexp.List:
		if n.Kind == sexp.List && n.Prefix == "" {
			switch n.Head() {
			case "local-file", "assume-source-relative-file-name":
				visit(n)
			}
		}
		for _, child := range n.Children {
			walkPathForms(child, visit)
		}
	case sexp.Quote:
		for _, child := range n.Children {
			walkPathForms(child, visit)
		}
	}
}

// defineModuleForm returns the first top-level (define-module …) of a file.
func defineModuleForm(src *sexp.Source) *sexp.Node {
	for _, form := range src.Root.Forms() {
		if form.Kind == sexp.List && form.Prefix == "" && form.Head() == "define-module" {
			return form
		}
	}
	return nil
}

// defineModuleEdit turns the header into a top-level (use-modules …) holding
// only external imports, or removes it when nothing external is left.
func defineModuleEdit(doc *repoDoc, form *sexp.Node, local map[string]bool) textEdit {
	items := externalModuleImports(doc, form, local)
	if len(items) == 0 {
		start, end := lineRange(doc.data, form)
		// 头部删除后紧跟的空行一并去掉，避免留下空文件头。
		if end < len(doc.data) && doc.data[end] == '\n' {
			end++
		}
		return textEdit{start, end, nil}
	}
	text := "(use-modules " + strings.Join(items, " ") + ")"
	return textEdit{form.Start, form.End, []byte(text)}
}

// externalModuleImports collects the #:use-module and #:autoload specs that
// are not part of the flattened set, verbatim.
func externalModuleImports(doc *repoDoc, form *sexp.Node, local map[string]bool) []string {
	forms := form.Forms()
	var items []string
	for i := 2; i < len(forms); i++ {
		if forms[i].Kind != sexp.Symbol || !strings.HasPrefix(forms[i].Text, "#:") {
			continue
		}
		kw := forms[i].Text
		valueFrom := i + 1
		valueTo := valueFrom + moduleClauseValues(kw, forms, valueFrom)
		if valueTo > len(forms) {
			valueTo = len(forms)
		}
		switch kw {
		case "#:use-module", "#:autoload":
			if valueFrom < len(forms) {
				spec := forms[valueFrom]
				name, ok := moduleNameOf(spec)
				if !ok || !local[name] {
					items = append(items, strings.TrimSpace(string(doc.data[spec.Start:spec.End])))
				}
			}
		}
		i = valueTo - 1
	}
	return items
}

// moduleClauseValues counts the data elements a define-module clause takes,
// so the scanner lands on the next keyword.
func moduleClauseValues(kw string, forms []*sexp.Node, from int) int {
	switch kw {
	case "#:pure", "#:no-backtrace":
		return 0
	case "#:autoload":
		n := 1
		for from+n < len(forms) && !isKeywordNode(forms[from+n]) {
			n++
		}
		return n
	case "#:use-module", "#:use-module-syntax", "#:export", "#:export-syntax",
		"#:re-export", "#:re-export-and-replace", "#:replace", "#:duplicates", "#:declarative?":
		return 1
	}
	if from < len(forms) && isKeywordNode(forms[from]) {
		return 0
	}
	return 1
}

func isKeywordNode(n *sexp.Node) bool {
	return n.Kind == sexp.Symbol && strings.HasPrefix(n.Text, "#:")
}

// definePublicEdits replaces the define-public keyword of every top-level
// definition, leaving the rest of the form untouched.
func definePublicEdits(doc *repoDoc) []textEdit {
	var edits []textEdit
	for _, form := range doc.src.Root.Forms() {
		if form.Kind != sexp.List || form.Prefix != "" || form.Head() != "define-public" {
			continue
		}
		forms := form.Forms()
		if len(forms) == 0 || forms[0].Kind != sexp.Symbol {
			continue
		}
		keyword := forms[0]
		edits = append(edits, textEdit{keyword.Start, keyword.End, []byte("define")})
	}
	return edits
}

// useModuleRemovalEdits removes the local modules from every top-level
// (use-modules …), together with the separators around them. A form left
// empty is removed whole.
func useModuleRemovalEdits(doc *repoDoc, local map[string]bool) []textEdit {
	var edits []textEdit
	for _, form := range doc.src.Root.Forms() {
		if !form.IsList("use-modules") || form.Prefix != "" {
			continue
		}
		items := form.Forms()[1:]
		if len(items) == 0 {
			continue
		}
		flags := make([]bool, len(items))
		dropped := 0
		for i, item := range items {
			name, ok := moduleNameOf(item)
			if ok && local[name] {
				flags[i] = true
				dropped++
			}
		}
		if dropped == 0 {
			continue
		}
		if dropped == len(items) {
			start, end := lineRange(doc.data, form)
			edits = append(edits, textEdit{start, end, nil})
			continue
		}
		for i := 0; i < len(items); {
			if !flags[i] {
				i++
				continue
			}
			j := i
			for j+1 < len(items) && flags[j+1] {
				j++
			}
			start := items[i].Start
			if i > 0 {
				start = items[i-1].End
			}
			end := items[j].End
			if j+1 < len(items) {
				end = items[j+1].Start
			}
			edits = append(edits, textEdit{start, end, nil})
			i = j + 1
		}
	}
	return edits
}

// movedLoadEdits repoints an existing literal (load "…") at the moved module
// instead of leaving a broken path behind.
func movedLoadEdits(doc *repoDoc, moves map[string]string) []textEdit {
	if len(moves) == 0 {
		return nil
	}
	var edits []textEdit
	for _, form := range doc.src.Root.Forms() {
		if !form.IsList("load") || form.Prefix != "" {
			continue
		}
		arg := form.SingleArgument("load")
		if arg == nil || arg.Kind != sexp.String {
			continue
		}
		value, ok := arg.Value()
		if !ok {
			continue
		}
		target := moves[filepath.ToSlash(filepath.Clean(value))]
		if target == "" {
			continue
		}
		edits = append(edits, textEdit{arg.Start, arg.End, []byte(sexp.QuoteString(target))})
	}
	return edits
}

func literalLoadPaths(src *sexp.Source) map[string]bool {
	out := map[string]bool{}
	for _, form := range src.Root.Forms() {
		if !form.IsList("load") || form.Prefix != "" {
			continue
		}
		arg := form.SingleArgument("load")
		if arg == nil || arg.Kind != sexp.String {
			continue
		}
		if value, ok := arg.Value(); ok {
			out[filepath.ToSlash(filepath.Clean(value))] = true
		}
	}
	return out
}

// loadInsertionOffset is the first byte after the import area: past the last
// top-level (use-modules …), or before the first form when there is none.
func loadInsertionOffset(src *sexp.Source, data []byte) int {
	forms := src.Root.Forms()
	last := -1
	for i, form := range forms {
		if form.IsList("use-modules") && form.Prefix == "" {
			last = i
		}
	}
	if last >= 0 {
		return endOfLine(data, forms[last].End)
	}
	if len(forms) > 0 {
		return forms[0].Start
	}
	return len(data)
}

func endOfLine(data []byte, pos int) int {
	if i := bytes.IndexByte(data[pos:], '\n'); i >= 0 {
		return pos + i + 1
	}
	return len(data)
}

// topLevelModuleImports lists the module specs a file imports at top level.
func topLevelModuleImports(doc *repoDoc) []*sexp.Node {
	var specs []*sexp.Node
	for _, form := range doc.src.Root.Forms() {
		if form.Kind != sexp.List || form.Prefix != "" {
			continue
		}
		switch form.Head() {
		case "use-modules":
			specs = append(specs, form.Forms()[1:]...)
		case "define-module":
			forms := form.Forms()
			for i := 2; i < len(forms); i++ {
				if forms[i].Kind != sexp.Symbol {
					continue
				}
				kw := forms[i].Text
				if kw != "#:use-module" && kw != "#:autoload" {
					continue
				}
				valueFrom := i + 1
				valueTo := valueFrom + moduleClauseValues(kw, forms, valueFrom)
				if valueTo > len(forms) {
					valueTo = len(forms)
				}
				if valueFrom < len(forms) {
					specs = append(specs, forms[valueFrom])
				}
				i = valueTo - 1
			}
		}
	}
	return specs
}

// moduleNameOf reads the module name of an import spec, with or without the
// ((my ns) #:select …) wrapper.
func moduleNameOf(node *sexp.Node) (string, bool) {
	if node == nil || node.Kind != sexp.List || node.Prefix != "" {
		return "", false
	}
	forms := node.Forms()
	if len(forms) == 0 {
		return "", false
	}
	if forms[0].Kind == sexp.List && forms[0].Prefix == "" {
		forms = forms[0].Forms()
	}
	parts := make([]string, 0, len(forms))
	for _, form := range forms {
		if form.Kind != sexp.Symbol && form.Kind != sexp.Number {
			return "", false
		}
		parts = append(parts, form.Text)
	}
	if len(parts) == 0 {
		return "", false
	}
	return strings.Join(parts, " "), true
}

// moduleFilePath turns a module name into its Guile path below a load path:
// "my system hardware" -> "my/system/hardware.scm".
func moduleFilePath(name string) string {
	parts := strings.Split(name, " ")
	for _, part := range parts {
		if part == "" || part == "." || part == ".." || strings.ContainsAny(part, `/\`) {
			return ""
		}
	}
	return strings.Join(parts, "/") + ".scm"
}

func readFlattenDoc(root, rel string) (*repoDoc, error) {
	data, err := os.ReadFile(filepath.Join(root, filepath.FromSlash(rel)))
	if err != nil {
		return nil, fmt.Errorf("%s: %w", rel, err)
	}
	if imbalance := sexp.Balance(data); len(imbalance) > 0 {
		first := imbalance[0]
		return nil, fmt.Errorf("%s:%d:%d: %s", rel, first.Line, first.Col, first.Message)
	}
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, fmt.Errorf("%s: %w", rel, err)
	}
	return &repoDoc{rel: rel, data: data, src: src}, nil
}

// flattenPath normalizes a command-line path: an absolute path inside the
// repository becomes repository-relative.
func flattenPath(root, path string) string {
	if filepath.IsAbs(path) {
		if rel, err := filepath.Rel(root, path); err == nil {
			path = rel
		}
	}
	return filepath.ToSlash(filepath.Clean(path))
}

// flattenRepoRel validates a command-line path against the repository root.
func flattenRepoRel(root, path, option string) (string, error) {
	rel := flattenPath(root, path)
	if !filepath.IsLocal(rel) {
		return "", usagef("%s 必须是仓库内路径: %s", option, path)
	}
	return rel, nil
}

func dirOf(rel string) string {
	return filepath.ToSlash(filepath.Dir(rel))
}

// printPreview reports the plan without touching the repository.
func (p *flattenPlan) printPreview(w io.Writer) {
	fmt.Fprintf(w, "预演：%d 个本地模块，%d 个文件将搬迁（未写盘，--apply 落盘）\n", len(p.modules), len(p.moves))
	if len(p.modules) == 0 {
		fmt.Fprintln(w, "\n没有可达的本地模块，无需搬迁")
		return
	}
	fmt.Fprintln(w, "\n拓扑序（被依赖者在前）：")
	for i, mod := range p.modules {
		fmt.Fprintf(w, "  %d. %s\n", i+1, mod.rel)
	}
	fmt.Fprintln(w, "\n搬迁计划：")
	for _, mod := range p.modules {
		if mod.newRel == mod.rel {
			fmt.Fprintf(w, "  %s（已在目标路径）\n", mod.rel)
			continue
		}
		fmt.Fprintf(w, "  %s -> %s\n", mod.rel, mod.newRel)
	}
	if len(p.sites) > 0 {
		fmt.Fprintln(w, "\n相对路径重算：")
		for _, site := range p.sites {
			fmt.Fprintf(w, "  %s:%d: %q -> %q\n", site.file, site.line, site.old, site.new)
		}
	}
	if p.opts.keepModules {
		fmt.Fprintf(w, "\n保留 define-module：入口不改写，部署时仍需 -L %s\n", p.opts.outDir)
	}
	changed := 0
	for _, file := range p.files {
		if bytes.Equal(file.doc.data, file.newData) {
			continue
		}
		if changed == 0 {
			fmt.Fprintln(w, "\n变更预览：")
		}
		changed++
		name := file.doc.rel
		if file.movedTo != "" {
			name = file.movedTo
		}
		fmt.Fprint(w, unifiedDiff(name, file.doc.data, file.newData))
	}
	if changed == 0 && len(p.moves) == 0 {
		fmt.Fprintln(w, "\n没有需要改写的文件")
	}
}

// apply writes every changed file atomically, then deletes the old paths of
// moved modules and the directories that became empty.
func (p *flattenPlan) apply(e *env) error {
	var changes []config.Change
	for _, file := range p.files {
		if file.movedTo == "" && bytes.Equal(file.doc.data, file.newData) {
			continue
		}
		if file.movedTo != "" {
			changes = append(changes, config.Change{
				File:    file.movedTo,
				New:     file.newData,
				Summary: "flatten-modules 搬迁模块",
			})
			continue
		}
		changes = append(changes, config.Change{
			File:    file.doc.rel,
			Old:     file.doc.data,
			New:     file.newData,
			Summary: "flatten-modules 展平模块",
		})
	}
	sort.SliceStable(changes, func(i, j int) bool { return changes[i].File < changes[j].File })
	if len(changes) == 0 {
		fmt.Fprintln(e.out, "没有需要改写的文件")
		return nil
	}
	if err := config.Write(&config.Repo{Root: p.opts.root}, changes, nil); err != nil {
		return err
	}
	removed := 0
	for _, mod := range p.moves {
		if err := os.Remove(filepath.Join(p.opts.root, filepath.FromSlash(mod.rel))); err != nil && !os.IsNotExist(err) {
			return fmt.Errorf("删除旧路径 %s: %w", mod.rel, err)
		}
		removed++
		p.removeEmptyDirs(mod.rel)
	}
	fmt.Fprintf(e.out, "已写入 %d 个文件，搬迁 %d 个（旧路径已删除）\n", len(changes), removed)
	for _, change := range changes {
		fmt.Fprintln(e.out, "  "+change.File)
	}
	return nil
}

// removeEmptyDirs deletes the old directories a move left behind, never
// climbing to the repository root or removing out-dir itself.
func (p *flattenPlan) removeEmptyDirs(oldRel string) {
	dir := dirOf(oldRel)
	for dir != "." && dir != "/" && dir != p.opts.outDir {
		if err := os.Remove(filepath.Join(p.opts.root, filepath.FromSlash(dir))); err != nil {
			return
		}
		dir = dirOf(dir)
	}
}
