// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strings"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

// orgTangleWarning is the fixed alert for an Org-babel repository: the .org
// source and its tangle target are two真相源, and any migration that edits
// only one of them gets overwritten by the next tangle.
const orgTangleWarning = "检测到 Org-babel tangle 双真相源，迁移前须一次性导出纯 Scheme 并切换真相源"

// auditReport is the G0 inventory of one repository. Everything the reader
// sees is registered here: the audit replaces config.Load precisely because
// that path silently drops shapes it does not model.
type auditReport struct {
	Repo        string          `json:"repo"`
	Files       []auditedFile   `json:"files"`
	Entries     []entrySite     `json:"entries"`
	Modules     moduleGraph     `json:"modules"`
	Patterns    patternReport   `json:"patterns"`
	Services    serviceTally    `json:"services"`
	Assets      []assetSite     `json:"assets"`
	Defines     defineTally     `json:"defines"`
	OrgTangles  []orgTangle     `json:"orgTangles"`
	ParseErrors []parseFailure  `json:"parseErrors"`
	Warnings    []string        `json:"warnings"`
	Complexity  complexityGrade `json:"complexity"`
}

// auditedFile is one inventoried file: .scm, .lock or .org.
type auditedFile struct {
	Path  string `json:"path"`
	Kind  string `json:"kind"`
	Lines int    `json:"lines"`
}

// entrySite is a candidate entry file: a conventional root name, or any file
// that contains an (operating-system …) or (home-environment …) form.
type entrySite struct {
	Path   string   `json:"path"`
	Line   int      `json:"line,omitempty"`
	Reason []string `json:"reason"`
}

// moduleGraph is the import topology: what the files declare, what they use
// and what they load. Dynamic loads are counted apart because their target
// cannot be known without running Guile.
type moduleGraph struct {
	Declares     []moduleDecl `json:"declares"`
	Imports      []importSite `json:"imports"`
	Loads        []loadSite   `json:"loads"`
	DynamicLoads int          `json:"dynamicLoads"`
}

type moduleDecl struct {
	Path string `json:"path"`
	Line int    `json:"line"`
	Name string `json:"name"`
}

type importSite struct {
	Path   string `json:"path"`
	Line   int    `json:"line"`
	Form   string `json:"form"`
	Module string `json:"module"`
}

type loadSite struct {
	Path    string `json:"path"`
	Line    int    `json:"line"`
	Target  string `json:"target,omitempty"`
	Literal bool   `json:"literal"`
	Expr    string `json:"expr,omitempty"`
	Exists  *bool  `json:"exists,omitempty"`
}

// patternReport lists the complex shapes that decide the migration level and
// the blind spots the program-side reader does not model yet.
type patternReport struct {
	Inherits        []siteRef `json:"inherits"`
	Transformations []siteRef `json:"transformations"`
	EmbeddedHome    []siteRef `json:"embeddedHome"`
	MetaCompilers   []siteRef `json:"metaCompilers"`
	Deploys         []siteRef `json:"deploys"`
	WrappedServices []siteRef `json:"wrappedServices"`
}

// siteRef locates one complex form and says why it is interesting.
type siteRef struct {
	Path   string `json:"path"`
	Line   int    `json:"line"`
	Detail string `json:"detail"`
}

// serviceTally classifies every service form. simple-service is aggregated by
// target service-type because those are the payloads the editor can model.
type serviceTally struct {
	Service          int           `json:"service"`
	SimpleService    int           `json:"simpleService"`
	SimpleByTarget   []targetCount `json:"simpleByTarget"`
	UdevRulesService int           `json:"udevRulesService"`
	ExtraSpecialFile int           `json:"extraSpecialFile"`
	ModifyServices   int           `json:"modifyServices"`
	WrappedInLet     int           `json:"wrappedInLet"`
	WrappedInBegin   int           `json:"wrappedInBegin"`
}

type targetCount struct {
	Target string `json:"target"`
	Count  int    `json:"count"`
}

// assetSite is one asset reference. A literal local-file path is resolved
// against its source file's directory, %repo-file against the repository
// root; anything non-literal carries its source expression and needs a human.
type assetSite struct {
	Path    string `json:"path"`
	Line    int    `json:"line"`
	Kind    string `json:"kind"`
	Literal bool   `json:"literal"`
	Target  string `json:"target,omitempty"`
	Expr    string `json:"expr,omitempty"`
	Exists  *bool  `json:"exists,omitempty"`
}

// defineTally counts top-level definitions by kind.
type defineTally struct {
	Variables  int `json:"variables"`
	Procedures int `json:"procedures"`
	Syntax     int `json:"syntax"`
	Total      int `json:"total"`
}

// orgTangle is one #+begin_src scheme block with a :tangle header.
type orgTangle struct {
	Source string `json:"source"`
	Line   int    `json:"line"`
	Target string `json:"target"`
	Exists bool   `json:"exists"`
}

type parseFailure struct {
	Path    string `json:"path"`
	Line    int    `json:"line,omitempty"`
	Col     int    `json:"col,omitempty"`
	Message string `json:"message"`
}

// complexityGrade is the migration verdict: the level bounded by the report
// §3.2 matrix, the share a text-rewriting pipeline can carry, and the actions
// that remain.
type complexityGrade struct {
	Level          int      `json:"level"`
	Label          string   `json:"label"`
	AutoMigratable int      `json:"autoMigratablePercent"`
	Reasons        []string `json:"reasons"`
	Deductions     []string `json:"deductions"`
	Actions        []string `json:"actions"`
}

// auditor accumulates one inventory.
type auditor struct {
	root       string
	report     auditReport
	entryIndex map[string]int
	simple     map[string]int
}

// runAudit is the audit subcommand body: read-only, one report to stdout.
func runAudit(e *env, p parsed) error {
	format := p.Str("format")
	if format == "" {
		format = "markdown"
	}
	if format != "json" && format != "markdown" {
		return usagef("--format 只接受 json 或 markdown，收到 %q", format)
	}
	if len(p.Positional) != 1 {
		return usagef("audit 需要一个仓库路径：gcmigrate audit <repo> [--format json|markdown]")
	}
	report, err := auditRepo(p.Positional[0])
	if err != nil {
		return err
	}
	if format == "json" {
		enc := json.NewEncoder(e.out)
		enc.SetIndent("", "  ")
		return enc.Encode(report)
	}
	return report.writeMarkdown(e.out)
}

// auditRepo inventories repo without writing anything.
func auditRepo(repo string) (*auditReport, error) {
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
	a := &auditor{root: root, entryIndex: map[string]int{}, simple: map[string]int{}}
	a.report.Repo = root
	if err := a.scan(); err != nil {
		return nil, err
	}
	a.finish()
	return &a.report, nil
}

// scan walks the repository in lexical order. .git and tmp are skipped; every
// other .scm, .lock and .org file is inventoried.
func (a *auditor) scan() error {
	return filepath.WalkDir(a.root, func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.IsDir() {
			if path != a.root && (d.Name() == ".git" || d.Name() == "tmp") {
				return fs.SkipDir
			}
			return nil
		}
		rel, err := filepath.Rel(a.root, path)
		if err != nil {
			return err
		}
		rel = filepath.ToSlash(rel)
		switch strings.ToLower(filepath.Ext(path)) {
		case ".scm":
			return a.scanScheme(rel, path)
		case ".lock":
			return a.inventory(rel, path, "lock")
		case ".org":
			return a.scanOrg(rel, path)
		}
		return nil
	})
}

// inventory records a file whose content is not parsed.
func (a *auditor) inventory(rel, path, kind string) error {
	data, err := os.ReadFile(path)
	if err != nil {
		return err
	}
	a.report.Files = append(a.report.Files, auditedFile{Path: rel, Kind: kind, Lines: lineCount(data)})
	return nil
}

func lineCount(data []byte) int {
	if len(data) == 0 {
		return 0
	}
	return bytes.Count(data, []byte("\n")) + 1
}

var conventionalEntries = []string{"config.scm", "system.scm", "home.scm"}

func (a *auditor) scanScheme(rel, path string) error {
	data, err := os.ReadFile(path)
	if err != nil {
		return err
	}
	a.report.Files = append(a.report.Files, auditedFile{Path: rel, Kind: "scheme", Lines: lineCount(data)})
	if slices.Contains(conventionalEntries, rel) {
		a.entry(rel, "conventional-name", 0)
	}
	src, err := sexp.Parse(data)
	if err != nil {
		a.report.ParseErrors = append(a.report.ParseErrors, parseFailureOf(rel, err))
		return nil
	}
	ctx := &formContext{a: a, file: rel, abs: path, src: src}
	for _, form := range src.Root.Forms() {
		a.countDefine(form)
		ctx.walk(form, false)
	}
	return nil
}

func parseFailureOf(rel string, err error) parseFailure {
	failure := parseFailure{Path: rel, Message: err.Error()}
	var located *sexp.ParseError
	if errors.As(err, &located) {
		failure.Line, failure.Col, failure.Message = located.Line, located.Col, located.Message
	}
	return failure
}

// entry registers one reason for a file to be an entry, keeping the first
// line seen for it.
func (a *auditor) entry(rel, reason string, line int) {
	idx, ok := a.entryIndex[rel]
	if !ok {
		a.report.Entries = append(a.report.Entries, entrySite{Path: rel})
		idx = len(a.report.Entries) - 1
		a.entryIndex[rel] = idx
	}
	site := &a.report.Entries[idx]
	if line > 0 && site.Line == 0 {
		site.Line = line
	}
	if !slices.Contains(site.Reason, reason) {
		site.Reason = append(site.Reason, reason)
	}
}

// countDefine tallies one top-level definition by kind: syntax, procedure
// (shorthand or lambda value) or variable.
func (a *auditor) countDefine(form *sexp.Node) {
	if form == nil || form.Kind != sexp.List || form.Prefix != "" {
		return
	}
	forms := form.Forms()
	if len(forms) == 0 || forms[0].Kind != sexp.Symbol {
		return
	}
	switch forms[0].Text {
	case "define-syntax", "define-syntax-rule":
		a.report.Defines.Syntax++
	case "define", "define*", "define-public", "define-public*":
		if len(forms) < 2 {
			return
		}
		target := forms[1]
		if target.Kind == sexp.List {
			a.report.Defines.Procedures++
			break
		}
		if len(forms) > 2 && forms[2].Kind == sexp.List && forms[2].Head() == "lambda" {
			a.report.Defines.Procedures++
			break
		}
		a.report.Defines.Variables++
	default:
		return
	}
	a.report.Defines.Total++
}

// formContext is one file's full-shape walk. wrappers is the open let/begin
// chain (service entries hidden below it are the known guix-center blind
// spot), heads the enclosing list heads (locates inherit sites), quoted marks
// ' data, where a (service …) is a value and not a service entry.
type formContext struct {
	a        *auditor
	file     string
	abs      string
	src      *sexp.Source
	wrappers []string
	heads    []string
}

func (c *formContext) walk(n *sexp.Node, quoted bool) {
	switch n.Kind {
	case sexp.File:
		for _, form := range n.Forms() {
			c.walk(form, quoted)
		}
	case sexp.Quote:
		// ' is data. Every other read macro (#~ gexp, ` quasiquote) may hold
		// evaluated code, so it keeps being walked as code: assets live there.
		data := quoted || n.Prefix == "'"
		for _, form := range n.Children {
			c.walk(form, data)
		}
	case sexp.List:
		c.list(n, quoted)
		head := n.Head()
		wrapper := !quoted && isWrapperHead(head)
		if wrapper {
			c.wrappers = append(c.wrappers, head)
		}
		if !quoted {
			c.heads = append(c.heads, head)
		}
		data := quoted || head == "quote"
		for i, form := range n.Forms() {
			c.walk(form, data && i > 0)
		}
		if !quoted {
			c.heads = c.heads[:len(c.heads)-1]
		}
		if wrapper {
			c.wrappers = c.wrappers[:len(c.wrappers)-1]
		}
	}
}

func isWrapperHead(head string) bool {
	switch head {
	case "let", "let*", "letrec", "letrec*", "begin":
		return true
	}
	return false
}

// list classifies one list form. Every branch records a site; nothing is
// skipped silently.
func (c *formContext) list(n *sexp.Node, quoted bool) {
	if quoted {
		return
	}
	a := c.a
	head := n.Head()
	switch head {
	case "define-module":
		c.moduleDecl(n)
	case "use-modules":
		for _, module := range n.Forms()[1:] {
			c.importOf(module, "use-modules")
		}
	case "load":
		c.load(n)
	case "operating-system", "home-environment":
		a.entry(c.file, head, c.line(n))
	case "inherit":
		a.report.Patterns.Inherits = append(a.report.Patterns.Inherits,
			siteRef{Path: c.file, Line: c.line(n), Detail: c.enclosure()})
	case "service", "simple-service", "udev-rules-service", "extra-special-file", "modify-services":
		c.service(n, head)
	case "local-file", "%repo-file", "plain-file", "program-file", "computed-file", "sops-secret":
		c.asset(n, head)
	case "make-rde-config", "rde-config", "rde-configuration":
		c.metaCompiler(n, head)
	case "mods":
		// (mods …) 也是 let 绑定的常见变量名，只有定义体与顶层 form 才是 DSL。
		if c.definitionContext() {
			c.metaCompiler(n, head)
		}
	case "deploy-machine":
		c.deploy(n, head)
	case "machine":
		// 部署用的 (machine (system …) (deployment …)) 才有 deployment 子节点，
		// 同名绑定或局部变量不构成集群标记。
		if n.Find("deployment") != nil {
			c.deploy(n, head)
		}
	}
	if head == "service" && len(n.Forms()) > 1 {
		if arg := n.Forms()[1]; arg.Kind == sexp.Symbol && arg.Text == "guix-home-service-type" {
			a.report.Patterns.EmbeddedHome = append(a.report.Patterns.EmbeddedHome,
				siteRef{Path: c.file, Line: c.line(n), Detail: c.excerpt(arg)})
		}
	}
	if strings.HasPrefix(head, "nonguix-transformation-") {
		a.report.Patterns.Transformations = append(a.report.Patterns.Transformations,
			siteRef{Path: c.file, Line: c.line(n), Detail: head})
	}
	if head == "compose" && wrapsTransformation(n) {
		a.report.Patterns.Transformations = append(a.report.Patterns.Transformations,
			siteRef{Path: c.file, Line: c.line(n), Detail: "compose"})
	}
}

// metaCompiler records one metaprogramming marker.
func (c *formContext) metaCompiler(n *sexp.Node, head string) {
	c.a.report.Patterns.MetaCompilers = append(c.a.report.Patterns.MetaCompilers,
		siteRef{Path: c.file, Line: c.line(n), Detail: head})
}

// deploy records one guix deploy cluster marker.
func (c *formContext) deploy(n *sexp.Node, head string) {
	c.a.report.Patterns.Deploys = append(c.a.report.Patterns.Deploys,
		siteRef{Path: c.file, Line: c.line(n), Detail: head})
}

// definitionContext reports whether the current form sits at the top level or
// directly in a definition body, not in a let binding list.
func (c *formContext) definitionContext() bool {
	if len(c.heads) == 0 {
		return true
	}
	switch c.heads[len(c.heads)-1] {
	case "define", "define*", "define-public", "define-public*", "define-module":
		return true
	}
	return false
}

// moduleDecl records (define-module NAME #:use-module … …) and its keyword
// imports.
func (c *formContext) moduleDecl(n *sexp.Node) {
	forms := n.Forms()
	decl := moduleDecl{Path: c.file, Line: c.line(n)}
	if len(forms) > 1 {
		decl.Name = c.excerpt(forms[1])
	}
	c.a.report.Modules.Declares = append(c.a.report.Modules.Declares, decl)
	for i := 1; i+1 < len(forms); i++ {
		if forms[i].Kind == sexp.Symbol && forms[i].Text == "#:use-module" {
			c.importOf(forms[i+1], "#:use-module")
		}
	}
}

// importOf records one imported module spec; rde/mods and (guix deploy) are
// the metaprogramming markers that put a repository behind a hard wall.
func (c *formContext) importOf(module *sexp.Node, form string) {
	site := importSite{Path: c.file, Line: c.line(module), Form: form, Module: c.excerpt(module)}
	c.a.report.Modules.Imports = append(c.a.report.Modules.Imports, site)
	names := symbolElements(module)
	if names["deploy"] && names["guix"] {
		c.a.report.Patterns.Deploys = append(c.a.report.Patterns.Deploys,
			siteRef{Path: c.file, Line: site.Line, Detail: "导入 " + site.Module})
	}
	if names["rde"] || names["mods"] {
		c.a.report.Patterns.MetaCompilers = append(c.a.report.Patterns.MetaCompilers,
			siteRef{Path: c.file, Line: site.Line, Detail: "导入 " + site.Module})
	}
}

// symbolElements collects the symbols of a module spec or any list.
func symbolElements(n *sexp.Node) map[string]bool {
	names := map[string]bool{}
	if n == nil {
		return names
	}
	for _, child := range n.Children {
		if child.Kind == sexp.Symbol {
			names[child.Text] = true
		}
	}
	return names
}

// wrapsTransformation reports whether a (compose …) holds a
// nonguix-transformation-* anywhere directly below it.
func wrapsTransformation(n *sexp.Node) bool {
	for _, child := range n.Forms() {
		switch {
		case child.Kind == sexp.List && strings.HasPrefix(child.Head(), "nonguix-transformation-"):
			return true
		case child.Kind == sexp.Symbol && strings.HasPrefix(child.Text, "nonguix-transformation-"):
			return true
		}
	}
	return false
}

// load records (load "…") and the non-literal (load (expr …)) blind spot.
func (c *formContext) load(n *sexp.Node) {
	a := c.a
	forms := n.Forms()
	site := loadSite{Path: c.file, Line: c.line(n), Literal: true}
	if len(forms) > 1 && forms[1].Kind == sexp.String {
		target, _ := forms[1].Value()
		site.Target = target
		site.Exists = existsAt(filepath.Dir(c.abs), target)
	} else {
		site.Literal = false
		if len(forms) > 1 {
			site.Expr = c.excerpt(forms[1])
		}
		a.report.Modules.DynamicLoads++
	}
	a.report.Modules.Loads = append(a.report.Modules.Loads, site)
}

// service classifies one service form and flags the let/begin wrapping that
// keeps it invisible to the program-side reader.
func (c *formContext) service(n *sexp.Node, head string) {
	a := c.a
	forms := n.Forms()
	switch head {
	case "service":
		a.report.Services.Service++
	case "simple-service":
		a.report.Services.SimpleService++
		target := "(缺少 target)"
		if len(forms) > 2 {
			target = c.excerpt(forms[2])
		}
		a.simple[target]++
	case "udev-rules-service":
		a.report.Services.UdevRulesService++
	case "extra-special-file":
		a.report.Services.ExtraSpecialFile++
	case "modify-services":
		a.report.Services.ModifyServices++
		return
	}
	letWrapped, beginWrapped := false, false
	for _, wrapper := range c.wrappers {
		if wrapper == "begin" {
			beginWrapped = true
		} else {
			letWrapped = true
		}
	}
	if letWrapped {
		a.report.Services.WrappedInLet++
	}
	if beginWrapped {
		a.report.Services.WrappedInBegin++
	}
	if letWrapped || beginWrapped {
		a.report.Patterns.WrappedServices = append(a.report.Patterns.WrappedServices,
			siteRef{Path: c.file, Line: c.line(n), Detail: strings.Join(c.wrappers, " > ")})
	}
}

// asset records one asset reference. A literal target is probed; a computed
// one can only be listed for manual review, because local-file resolves a
// non-literal path against the working directory.
func (c *formContext) asset(n *sexp.Node, head string) {
	forms := n.Forms()
	site := assetSite{Path: c.file, Line: c.line(n), Kind: head}
	if len(forms) > 1 {
		if arg := forms[1]; arg.Kind == sexp.String {
			target, _ := arg.Value()
			site.Literal = true
			site.Target = target
			switch head {
			case "local-file":
				site.Exists = existsAt(filepath.Dir(c.abs), target)
			case "%repo-file":
				site.Exists = existsAt(c.a.root, target)
			}
		} else {
			site.Expr = c.excerpt(forms[1])
		}
	}
	c.a.report.Assets = append(c.a.report.Assets, site)
}

// existsAt reports whether target exists below base, nil when target is
// absolute or the probe failed for a reason other than absence.
func existsAt(base, target string) *bool {
	path := target
	if !filepath.IsAbs(path) {
		path = filepath.Join(base, path)
	}
	_, err := os.Stat(path)
	switch {
	case err == nil:
		yes := true
		return &yes
	case errors.Is(err, fs.ErrNotExist):
		no := false
		return &no
	}
	return nil
}

// scanOrg finds Org-babel scheme blocks with a :tangle target, the two-truth
// marker of a literary config repository.
func (a *auditor) scanOrg(rel, path string) error {
	data, err := os.ReadFile(path)
	if err != nil {
		return err
	}
	a.report.Files = append(a.report.Files, auditedFile{Path: rel, Kind: "org", Lines: lineCount(data)})
	pending := ""
	for i, line := range strings.Split(string(data), "\n") {
		trimmed := strings.TrimSpace(line)
		switch {
		case strings.HasPrefix(strings.ToLower(trimmed), "#+header:"):
			if target := orgTangleArg(trimmed); target != "" {
				pending = target
			}
			continue
		case strings.HasPrefix(strings.ToLower(trimmed), "#+begin_src"):
			fields := strings.Fields(trimmed)
			lang := ""
			if len(fields) > 1 {
				lang = strings.ToLower(fields[1])
			}
			if lang != "scheme" && lang != "guile" {
				pending = ""
				continue
			}
			target := orgTangleArg(trimmed)
			if target == "" {
				target = pending
			}
			pending = ""
			if target == "" || strings.EqualFold(target, "no") {
				continue
			}
			_, statErr := os.Stat(filepath.Join(a.root, filepath.Dir(rel), target))
			a.report.OrgTangles = append(a.report.OrgTangles, orgTangle{
				Source: rel, Line: i + 1, Target: target, Exists: statErr == nil,
			})
		default:
			pending = ""
		}
	}
	return nil
}

// orgTangleArg returns the :tangle argument of an Org header line.
func orgTangleArg(line string) string {
	fields := strings.Fields(line)
	for i := 0; i+1 < len(fields); i++ {
		if strings.EqualFold(fields[i], ":tangle") {
			return fields[i+1]
		}
	}
	return ""
}

// enclosure describes where a form sits, for inherit sites.
func (c *formContext) enclosure() string {
	if len(c.heads) == 0 {
		return "顶层"
	}
	return strings.Join(c.heads, " > ")
}

// excerpt squashes a node's source into one display line, truncated.
func (c *formContext) excerpt(n *sexp.Node) string {
	return squash(string(c.src.Data[n.Start:n.End]))
}

func (c *formContext) line(n *sexp.Node) int {
	line, _ := c.src.LineCol(n.Start)
	return line
}

// squash collapses whitespace and clips long text; it is display only and
// never written back.
func squash(text string) string {
	const limit = 160
	flat := strings.Join(strings.Fields(text), " ")
	if len(flat) > limit {
		return flat[:limit] + "…"
	}
	return flat
}

// finish derives the aggregated facts: sorted simple-service targets, the
// warnings list and the complexity grade.
func (a *auditor) finish() {
	for _, target := range slices.Sorted(maps.Keys(a.simple)) {
		a.report.Services.SimpleByTarget = append(a.report.Services.SimpleByTarget,
			targetCount{Target: target, Count: a.simple[target]})
	}
	a.report.Warnings = a.warnings()
	a.report.Complexity = gradeComplexity(&a.report)
	a.report.Files = nonNil(a.report.Files)
	a.report.Entries = nonNil(a.report.Entries)
	a.report.Modules.Declares = nonNil(a.report.Modules.Declares)
	a.report.Modules.Imports = nonNil(a.report.Modules.Imports)
	a.report.Modules.Loads = nonNil(a.report.Modules.Loads)
	a.report.Patterns.Inherits = nonNil(a.report.Patterns.Inherits)
	a.report.Patterns.Transformations = nonNil(a.report.Patterns.Transformations)
	a.report.Patterns.EmbeddedHome = nonNil(a.report.Patterns.EmbeddedHome)
	a.report.Patterns.MetaCompilers = nonNil(a.report.Patterns.MetaCompilers)
	a.report.Patterns.Deploys = nonNil(a.report.Patterns.Deploys)
	a.report.Patterns.WrappedServices = nonNil(a.report.Patterns.WrappedServices)
	a.report.Services.SimpleByTarget = nonNil(a.report.Services.SimpleByTarget)
	a.report.Assets = nonNil(a.report.Assets)
	a.report.OrgTangles = nonNil(a.report.OrgTangles)
	a.report.ParseErrors = nonNil(a.report.ParseErrors)
	a.report.Complexity.Reasons = nonNil(a.report.Complexity.Reasons)
	a.report.Complexity.Deductions = nonNil(a.report.Complexity.Deductions)
	a.report.Complexity.Actions = nonNil(a.report.Complexity.Actions)
}

func nonNil[T any](items []T) []T {
	if items == nil {
		return []T{}
	}
	return items
}

// warnings turns the blind spots into sentences a user can act on.
func (a *auditor) warnings() []string {
	var warnings []string
	if n := len(a.report.OrgTangles); n > 0 {
		var targets []string
		for _, tangle := range a.report.OrgTangles {
			targets = append(targets, tangle.Source+" → "+tangle.Target)
		}
		warnings = append(warnings, fmt.Sprintf("%s（%d 处：%s）", orgTangleWarning, n, strings.Join(targets, "，")))
	}
	if n := a.report.Modules.DynamicLoads; n > 0 {
		warnings = append(warnings, fmt.Sprintf("非字面 (load …) 共 %d 处：静态盘点无法知道加载了哪个文件，迁移前须人工确认", n))
	}
	dynamic, missing := a.report.assetGaps()
	if dynamic > 0 {
		warnings = append(warnings, fmt.Sprintf("非字面资产表达式共 %d 处：local-file 在非字面路径下按工作目录解析，必须人工核查", dynamic))
	}
	if missing > 0 {
		warnings = append(warnings, fmt.Sprintf("字面 local-file/%%repo-file 目标缺失 %d 处：先补齐目标文件再迁移", missing))
	}
	if n := len(a.report.Patterns.MetaCompilers); n > 0 {
		warnings = append(warnings, fmt.Sprintf("检出 rde/mods 元编译器形 %d 处：Level 4 硬墙，拍平会摧毁原有抽象", n))
	}
	if n := len(a.report.Patterns.Deploys); n > 0 {
		warnings = append(warnings, fmt.Sprintf("检出 guix deploy 多机集群标记 %d 处：只有单机子集可能机械迁移", n))
	}
	if n := len(a.report.ParseErrors); n > 0 {
		warnings = append(warnings, fmt.Sprintf("%d 个文件读取失败：对这些文件的盘点存在盲区", n))
	}
	return warnings
}

// assetGaps counts non-literal asset expressions and missing literal targets.
func (r *auditReport) assetGaps() (dynamic, missing int) {
	for _, asset := range r.Assets {
		if !asset.Literal {
			if asset.Kind == "local-file" || asset.Kind == "%repo-file" {
				dynamic++
			}
			continue
		}
		if asset.Exists != nil && !*asset.Exists {
			missing++
		}
	}
	return dynamic, missing
}

// deduction is one reason the automatic share shrinks: n findings, each worth
// per points, capped at cap.
type deduction struct {
	label string
	n     int
	per   int
	cap   int
}

// gradeComplexity maps the findings onto the report §3.2 matrix: the level is
// the strongest signal, the percentage the text-rewriting pipeline can carry.
func gradeComplexity(r *auditReport) complexityGrade {
	grade := complexityGrade{Level: 1, AutoMigratable: 100}
	raise := func(level int, reason string) {
		if level > grade.Level {
			grade.Level = level
		}
		grade.Reasons = append(grade.Reasons, reason)
	}
	dynamicAssets, literalAssets, generated, secrets, literalLoads, schemeFiles := 0, 0, 0, 0, 0, 0
	for _, file := range r.Files {
		if file.Kind == "scheme" {
			schemeFiles++
		}
	}
	for _, asset := range r.Assets {
		switch asset.Kind {
		case "plain-file", "program-file", "computed-file":
			generated++
		case "sops-secret":
			secrets++
		case "local-file", "%repo-file":
			if asset.Literal {
				literalAssets++
			} else {
				dynamicAssets++
			}
		}
	}
	for _, load := range r.Modules.Loads {
		if load.Literal {
			literalLoads++
		}
	}
	meta := len(r.Patterns.MetaCompilers)
	deploys := len(r.Patterns.Deploys)
	wrapped := len(r.Patterns.WrappedServices)

	// Level 4 first: a hard wall outranks everything below it.
	if meta > 0 {
		raise(4, fmt.Sprintf("rde/mods 元编译器形 %d 处", meta))
	}
	if deploys > 0 {
		raise(4, fmt.Sprintf("guix deploy 多机集群标记 %d 处", deploys))
	}
	// Level 3: the shapes that need a human decision before text rewriting.
	if n := len(r.OrgTangles); n > 0 {
		raise(3, fmt.Sprintf("Org-babel tangle 双真相源 %d 处", n))
	}
	if r.Modules.DynamicLoads > 0 {
		raise(3, fmt.Sprintf("非字面 (load …) %d 处", r.Modules.DynamicLoads))
	}
	if dynamicAssets > 0 {
		raise(3, fmt.Sprintf("非字面资产表达式 %d 处", dynamicAssets))
	}
	if wrapped > 0 {
		raise(3, fmt.Sprintf("let/begin 包裹的服务条目 %d 处", wrapped))
	}
	// Level 2: fully mechanical once the toolchain supports the shape.
	if n := len(r.Modules.Declares); n > 0 {
		raise(2, fmt.Sprintf("define-module 模块系统 %d 个", n))
	}
	if n := len(r.Patterns.Inherits); n > 0 {
		raise(2, fmt.Sprintf("(inherit …) 继承 %d 处", n))
	}
	if n := len(r.Patterns.Transformations); n > 0 {
		raise(2, fmt.Sprintf("nonguix/compose 变换管道 %d 处", n))
	}
	if n := len(r.Patterns.EmbeddedHome); n > 0 {
		raise(2, fmt.Sprintf("内嵌 guix-home-service-type %d 处", n))
	}
	if schemeFiles > 1 || literalLoads > 0 {
		raise(2, fmt.Sprintf("多文件或 load 图（%d 个 scheme 文件，%d 处字面 load）", schemeFiles, literalLoads))
	}

	deductions := []deduction{
		{"define-module 需 G1 展平", len(r.Modules.Declares), 5, 5},
		{"(inherit …) 需穿透或展平", len(r.Patterns.Inherits), 3, 9},
		{"nonguix/compose 变换需展开", len(r.Patterns.Transformations), 10, 10},
		{"内嵌 Home 需原生识别", len(r.Patterns.EmbeddedHome), 5, 10},
		{"字面 load 图需拓扑重排", literalLoads, 2, 10},
		{"字面资产路径需重算", literalAssets, 1, 5},
		{"sops-secret 密文需保留", secrets, 5, 10},
		{"let/begin 包裹的服务需解包", wrapped, 3, 9},
		{"computed-file/program-file 工厂需改写", generated, 2, 6},
		{"Org tangle 须先导出纯 Scheme", len(r.OrgTangles), 20, 20},
		{"非字面 (load …) 须人工追踪", r.Modules.DynamicLoads, 15, 30},
		{"非字面资产须人工核查", dynamicAssets, 10, 20},
		{"读取失败文件须修复", len(r.ParseErrors), 10, 20},
	}
	grade.Label = fmt.Sprintf("Level %d", grade.Level)
	for _, item := range deductions {
		if item.n == 0 {
			continue
		}
		penalty := item.n * item.per
		if penalty > item.cap {
			penalty = item.cap
		}
		grade.AutoMigratable -= penalty
		grade.Deductions = append(grade.Deductions,
			fmt.Sprintf("%s：%d 处（-%d%%）", item.label, item.n, penalty))
	}
	// 分级区间：Level 1 近全自动，Level 2 高，Level 3 中，Level 4 为硬墙。
	// 扣分只在区间内定位，不让一堆小扣分把 Level 3 压成 0。
	bands := map[int][2]int{1: {90, 100}, 2: {70, 90}, 3: {20, 70}, 4: {0, 0}}
	if band, ok := bands[grade.Level]; ok {
		grade.AutoMigratable = min(max(grade.AutoMigratable, band[0]), band[1])
	}
	grade.Actions = actionsFor(r, dynamicAssets, generated)
	return grade
}

// actionsFor turns the findings into the next concrete step, one per shape.
func actionsFor(r *auditReport, dynamicAssets, generated int) []string {
	var actions []string
	if len(r.Patterns.MetaCompilers) > 0 || len(r.Patterns.Deploys) > 0 {
		actions = append(actions, "Level 4 硬墙：保留原仓库，只把单机子集复制出来迁移；不要展平元编译器")
	}
	if len(r.OrgTangles) > 0 {
		actions = append(actions, orgTangleWarning+"；导出后用 verify --record 重记基线")
	}
	if n := r.Modules.DynamicLoads; n > 0 {
		actions = append(actions, fmt.Sprintf("人工追踪 %d 处非字面 (load …)，改成字面路径后重跑 audit", n))
	}
	if dynamicAssets > 0 {
		actions = append(actions, fmt.Sprintf("人工核查 %d 处非字面资产表达式，改为字面路径或 %%repo-file", dynamicAssets))
	}
	if n := len(r.Patterns.WrappedServices); n > 0 {
		actions = append(actions, fmt.Sprintf("解包 %d 处 let/begin 包裹的服务，使其成为集合内的兄弟条目（G8 前提）", n))
	}
	if len(r.Patterns.Inherits) > 0 {
		actions = append(actions, "gcmigrate expand-transforms 展平单层 inherit，或交给 M4 原生继承支持")
	}
	if len(r.Patterns.Transformations) > 0 {
		actions = append(actions, "gcmigrate expand-transforms 展开 nonguix-transformation-* compose 管道，展开前后比对 derivation")
	}
	if len(r.Patterns.EmbeddedHome) > 0 {
		actions = append(actions, "保留 (service guix-home-service-type …) 原样，由 M4 原生识别；不要拆出独立 home.scm")
	}
	if len(r.Modules.Declares) > 0 {
		actions = append(actions, "gcmigrate flatten-modules 展平 -L 模块树，并按新旧目录差重算 local-file 相对路径")
	}
	if generated > 0 {
		actions = append(actions, fmt.Sprintf("把 %d 处 computed-file/program-file 工厂改为外置脚本文件（G4 的起点）", generated))
	}
	if missing := len(r.ParseErrors); missing > 0 {
		actions = append(actions, fmt.Sprintf("修复 %d 个读取失败的文件后重跑 audit，否则盘点存在盲区", missing))
	}
	if len(actions) == 0 {
		actions = append(actions, "无盲区：直接进入 G1 目录重组，每阶段用 verify --check 卡住 derivation")
	}
	return actions
}

// writeMarkdown renders the report as the readable review document.
func (r *auditReport) writeMarkdown(w io.Writer) error {
	var b strings.Builder
	fmt.Fprintf(&b, "# gcmigrate audit：%s\n\n", r.Repo)
	b.WriteString("基于 internal/sexp 的全形遍历（不走会静默丢形的 config.Load），零写入；所有盲区都列出。\n\n")

	scheme, locks, orgs := 0, 0, 0
	for _, file := range r.Files {
		switch file.Kind {
		case "scheme":
			scheme++
		case "lock":
			locks++
		case "org":
			orgs++
		}
	}
	dynamicAssets, missing := r.assetGaps()
	blind := []string{}
	if r.Modules.DynamicLoads > 0 {
		blind = append(blind, fmt.Sprintf("非字面 load %d", r.Modules.DynamicLoads))
	}
	if dynamicAssets > 0 {
		blind = append(blind, fmt.Sprintf("非字面 asset %d", dynamicAssets))
	}
	if len(r.OrgTangles) > 0 {
		blind = append(blind, fmt.Sprintf("Org tangle %d", len(r.OrgTangles)))
	}
	if len(r.ParseErrors) > 0 {
		blind = append(blind, fmt.Sprintf("读取失败 %d", len(r.ParseErrors)))
	}
	blindText := "无"
	if len(blind) > 0 {
		blindText = strings.Join(blind, "、")
	}
	fmt.Fprintf(&b, "## 结论\n\n| 项 | 值 |\n|---|---|\n")
	fmt.Fprintf(&b, "| 复杂度分级 | %s |\n", r.Complexity.Label)
	fmt.Fprintf(&b, "| 自动迁移比例估算 | %d%% |\n", r.Complexity.AutoMigratable)
	fmt.Fprintf(&b, "| 文件 | %d scheme / %d lock / %d org |\n", scheme, locks, orgs)
	fmt.Fprintf(&b, "| 顶层 define | %d（变量 %d / 过程 %d / 语法 %d） |\n",
		r.Defines.Total, r.Defines.Variables, r.Defines.Procedures, r.Defines.Syntax)
	fmt.Fprintf(&b, "| 服务条目合计 | %d |\n", r.Services.Service+r.Services.SimpleService+
		r.Services.UdevRulesService+r.Services.ExtraSpecialFile)
	fmt.Fprintf(&b, "| 资产引用 | %d（缺失 %d，需人工核查 %d） |\n", len(r.Assets), missing, dynamicAssets)
	fmt.Fprintf(&b, "| 盲区 | %s |\n\n", blindText)

	if len(r.Warnings) > 0 {
		b.WriteString("## 告警\n\n")
		for _, warning := range r.Warnings {
			fmt.Fprintf(&b, "- %s\n", warning)
		}
		b.WriteString("\n")
	}

	b.WriteString("## 入口候选\n\n")
	if len(r.Entries) == 0 {
		b.WriteString("无：仓库里没有 config.scm/system.scm/home.scm，也没有 (operating-system …)/(home-environment …)。\n\n")
	} else {
		b.WriteString("| 文件 | 行 | 依据 |\n|---|---|---|\n")
		for _, entry := range r.Entries {
			fmt.Fprintf(&b, "| `%s` | %d | %s |\n", entry.Path, entry.Line, strings.Join(entry.Reason, "、"))
		}
		b.WriteString("\n")
	}

	b.WriteString("## 模块拓扑\n\n")
	b.WriteString("### define-module\n\n")
	writeModuleTable(&b, r.Modules.Declares)
	b.WriteString("### 导入（#:use-module / use-modules）\n\n")
	if len(r.Modules.Imports) == 0 {
		b.WriteString("无。\n\n")
	} else {
		b.WriteString("| 文件 | 行 | 形式 | 模块 |\n|---|---|---|---|\n")
		for _, site := range r.Modules.Imports {
			fmt.Fprintf(&b, "| `%s` | %d | `%s` | `%s` |\n", site.Path, site.Line, site.Form, site.Module)
		}
		b.WriteString("\n")
	}
	b.WriteString("### load\n\n")
	if len(r.Modules.Loads) == 0 {
		b.WriteString("无。\n\n")
	} else {
		b.WriteString("| 文件 | 行 | 目标 | 状态 |\n|---|---|---|---|\n")
		for _, site := range r.Modules.Loads {
			target, state := site.Target, assetState(site.Literal, site.Exists)
			if !site.Literal {
				target = site.Expr
			}
			fmt.Fprintf(&b, "| `%s` | %d | `%s` | %s |\n", site.Path, site.Line, target, state)
		}
		b.WriteString("\n")
	}
	if r.Modules.DynamicLoads > 0 {
		fmt.Fprintf(&b, "非字面 `(load …)` %d 处：静态盘点无法追踪目标文件，迁移前须人工确认。\n\n", r.Modules.DynamicLoads)
	}

	b.WriteString("## 复杂模式\n\n")
	b.WriteString("| 模式 | 数量 |\n|---|---|\n")
	fmt.Fprintf(&b, "| `(operating-system/home-environment (inherit …))` | %d |\n", len(r.Patterns.Inherits))
	fmt.Fprintf(&b, "| nonguix/compose 变换管道 | %d |\n", len(r.Patterns.Transformations))
	fmt.Fprintf(&b, "| 内嵌 `(service guix-home-service-type …)` | %d |\n", len(r.Patterns.EmbeddedHome))
	fmt.Fprintf(&b, "| let/begin 包裹的服务 | %d（let 系 %d / begin %d） |\n",
		len(r.Patterns.WrappedServices), r.Services.WrappedInLet, r.Services.WrappedInBegin)
	fmt.Fprintf(&b, "| rde/mods 元编译器形 | %d |\n", len(r.Patterns.MetaCompilers))
	fmt.Fprintf(&b, "| guix deploy 多机集群标记 | %d |\n\n", len(r.Patterns.Deploys))
	writeSites(&b, "inherit", r.Patterns.Inherits)
	writeSites(&b, "变换管道", r.Patterns.Transformations)
	writeSites(&b, "内嵌 Home", r.Patterns.EmbeddedHome)
	writeSites(&b, "包裹的服务", r.Patterns.WrappedServices)
	writeSites(&b, "元编译器", r.Patterns.MetaCompilers)
	writeSites(&b, "deploy", r.Patterns.Deploys)

	b.WriteString("## 服务条目分类\n\n")
	b.WriteString("| 类别 | 数量 |\n|---|---|\n")
	fmt.Fprintf(&b, "| `(service …)` | %d |\n", r.Services.Service)
	fmt.Fprintf(&b, "| `(simple-service …)` | %d |\n", r.Services.SimpleService)
	fmt.Fprintf(&b, "| `(udev-rules-service …)` | %d |\n", r.Services.UdevRulesService)
	fmt.Fprintf(&b, "| `(extra-special-file …)` | %d |\n", r.Services.ExtraSpecialFile)
	fmt.Fprintf(&b, "| `modify-services` | %d |\n", r.Services.ModifyServices)
	fmt.Fprintf(&b, "| let 包裹的条目 | %d |\n", r.Services.WrappedInLet)
	fmt.Fprintf(&b, "| begin 包裹的条目 | %d |\n", r.Services.WrappedInBegin)
	b.WriteString("\n")
	if len(r.Services.SimpleByTarget) > 0 {
		b.WriteString("### simple-service 按 target 聚合\n\n| target | 数量 |\n|---|---|\n")
		for _, target := range r.Services.SimpleByTarget {
			fmt.Fprintf(&b, "| `%s` | %d |\n", target.Target, target.Count)
		}
		b.WriteString("\n")
	}

	b.WriteString("## 资产引用\n\n")
	if len(r.Assets) == 0 {
		b.WriteString("无。\n\n")
	} else {
		b.WriteString("| 文件 | 行 | 类型 | 目标 / 表达式 | 状态 |\n|---|---|---|---|---|\n")
		for _, asset := range r.Assets {
			target := asset.Target
			if !asset.Literal {
				target = asset.Expr
			}
			fmt.Fprintf(&b, "| `%s` | %d | `%s` | `%s` | %s |\n",
				asset.Path, asset.Line, asset.Kind, target, assetState(asset.Literal, asset.Exists))
		}
		b.WriteString("\n")
	}

	b.WriteString("## 读取失败\n\n")
	if len(r.ParseErrors) == 0 {
		b.WriteString("无。\n\n")
	} else {
		b.WriteString("| 文件 | 行 | 列 | 信息 |\n|---|---|---|---|\n")
		for _, failure := range r.ParseErrors {
			fmt.Fprintf(&b, "| `%s` | %d | %d | %s |\n", failure.Path, failure.Line, failure.Col, failure.Message)
		}
		b.WriteString("\n")
	}

	b.WriteString("## Org-babel 双真相源\n\n")
	if len(r.OrgTangles) == 0 {
		b.WriteString("无 tangle 块。\n\n")
	} else {
		fmt.Fprintf(&b, "**%s**\n\n", orgTangleWarning)
		b.WriteString("| 源 | 行 | tangle 目标 | 目标存在 |\n|---|---|---|---|\n")
		for _, tangle := range r.OrgTangles {
			fmt.Fprintf(&b, "| `%s` | %d | `%s` | %s |\n", tangle.Source, tangle.Line, tangle.Target, yesNo(tangle.Exists))
		}
		b.WriteString("\n")
	}

	b.WriteString("## 复杂度判定与行动\n\n")
	b.WriteString("### 分级依据\n\n")
	if len(r.Complexity.Reasons) == 0 {
		b.WriteString("无复杂模式：单文件、无继承、无变换、无动态资产。\n\n")
	} else {
		for _, reason := range r.Complexity.Reasons {
			fmt.Fprintf(&b, "- %s\n", reason)
		}
		b.WriteString("\n")
	}
	if len(r.Complexity.Deductions) > 0 {
		b.WriteString("### 比例扣减\n\n")
		for _, item := range r.Complexity.Deductions {
			fmt.Fprintf(&b, "- %s\n", item)
		}
		b.WriteString("\n")
	}
	b.WriteString("### 逐条行动建议\n\n")
	for i, action := range r.Complexity.Actions {
		fmt.Fprintf(&b, "%d. %s\n", i+1, action)
	}
	b.WriteString("\n")

	_, err := io.WriteString(w, b.String())
	return err
}

func writeModuleTable(b *strings.Builder, declares []moduleDecl) {
	if len(declares) == 0 {
		b.WriteString("无。\n\n")
		return
	}
	b.WriteString("| 文件 | 行 | 模块 |\n|---|---|---|\n")
	for _, decl := range declares {
		fmt.Fprintf(b, "| `%s` | %d | `%s` |\n", decl.Path, decl.Line, decl.Name)
	}
	b.WriteString("\n")
}

func writeSites(b *strings.Builder, label string, sites []siteRef) {
	if len(sites) == 0 {
		return
	}
	fmt.Fprintf(b, "### %s\n\n| 文件 | 行 | 位置 |\n|---|---|---|\n", label)
	for _, site := range sites {
		fmt.Fprintf(b, "| `%s` | %d | %s |\n", site.Path, site.Line, site.Detail)
	}
	b.WriteString("\n")
}

// assetState renders whether a reference's target was found.
func assetState(literal bool, exists *bool) string {
	switch {
	case !literal:
		return "需人工核查"
	case exists == nil:
		return "未探测"
	case *exists:
		return "存在"
	}
	return "**缺失**"
}

func yesNo(ok bool) string {
	if ok {
		return "是"
	}
	return "否"
}
