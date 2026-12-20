// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package main

import (
	"bytes"
	"fmt"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// transformSite is one ((compose (nonguix-transformation-…)) TARGET) or
// ((nonguix-transformation-…)) TARGET) application. TARGET is an
// operating-system record or a symbol naming one.
type transformSite struct {
	doc     *repoDoc
	wrapper *sexp.Node
	operand *sexp.Node
	steps   []*sexp.Node
}

// defineSite is one top-level (define NAME VALUE).
type defineSite struct {
	doc   *repoDoc
	def   *sexp.Node
	value *sexp.Node
}

// osExpansion accumulates the fields and services one operating-system
// record receives from every transformation applied to it.
type osExpansion struct {
	doc            *repoDoc
	os             *sexp.Node
	fields         []string
	fieldValues    map[string]string
	services       []string
	serviceKeys    map[string]bool
	serviceComment []string
}

// editBatch is the pending edits of one file plus the imports they need.
type editBatch struct {
	doc     *repoDoc
	edits   []textEdit
	inserts map[int][]string
	modules []string
	notes   []string
	summary []string
}

// transformPlan is the whole preview: per-file edits and per-record
// expansions, finalized together so inserts at one offset stay ordered.
type transformPlan struct {
	docs       *repoDocs
	flatten    bool
	batches    map[string]*editBatch
	batchOrder []string
	expansions map[*sexp.Node]*osExpansion
	expandSeq  []*osExpansion
	notes      []string
	summary    []string
}

func runExpandTransforms(e *env, p parsed) error {
	if len(p.Positional) != 1 {
		return usagef("expand-transforms 需要一个仓库路径：gcmigrate expand-transforms <repo> [--entry config.scm] [--flatten-inherit] [--apply]")
	}
	entry := p.Str("entry")
	if entry == "" {
		entry = "config.scm"
	}
	docs, err := loadRepoDocs(p.Positional[0], []entryRequest{{rel: entry, required: true}})
	if err != nil {
		return err
	}
	for _, note := range docs.notes {
		fmt.Fprintln(e.errOut, "gcmigrate expand-transforms:", note)
	}
	plan, err := planTransforms(docs, p.Given("flatten-inherit"))
	if err != nil {
		return err
	}
	for _, note := range plan.notes {
		fmt.Fprintln(e.errOut, "gcmigrate expand-transforms:", note)
	}
	changes, err := plan.changes()
	if err != nil {
		return err
	}
	if len(plan.summary) > 0 {
		fmt.Fprintln(e.out, "计划:")
		for _, line := range plan.summary {
			fmt.Fprintln(e.out, "  "+line)
		}
	}
	return reportChanges(e, docs.root, changes, p.Given("apply"))
}

func planTransforms(docs *repoDocs, flatten bool) (*transformPlan, error) {
	tp := &transformPlan{
		docs:       docs,
		flatten:    flatten,
		batches:    map[string]*editBatch{},
		expansions: map[*sexp.Node]*osExpansion{},
	}
	for _, rel := range docs.order {
		for _, site := range findTransformSites(docs.byName[rel]) {
			if err := tp.expandSite(site); err != nil {
				return nil, err
			}
		}
	}
	if flatten {
		for _, rel := range docs.order {
			if err := tp.flattenInherits(docs.byName[rel]); err != nil {
				return nil, err
			}
		}
	}
	return tp, nil
}

func (tp *transformPlan) batch(doc *repoDoc) *editBatch {
	if b, ok := tp.batches[doc.rel]; ok {
		return b
	}
	b := &editBatch{doc: doc, inserts: map[int][]string{}}
	tp.batches[doc.rel] = b
	tp.batchOrder = append(tp.batchOrder, doc.rel)
	return b
}

func (b *editBatch) insert(pos int, text string) {
	if text == "" {
		return
	}
	b.inserts[pos] = append(b.inserts[pos], text)
}

func (b *editBatch) needModule(module string) {
	for _, have := range b.modules {
		if have == module {
			return
		}
	}
	b.modules = append(b.modules, module)
}

func (b *editBatch) note(format string, args ...any) {
	b.notes = append(b.notes, fmt.Sprintf(format, args...))
}

func (b *editBatch) plan(line string) {
	b.summary = append(b.summary, line)
}

// findTransformSites walks a file and collects transformation wrappers,
// without descending into them or into quoted data.
func findTransformSites(doc *repoDoc) []transformSite {
	var sites []transformSite
	var walk func(*sexp.Node)
	walk = func(n *sexp.Node) {
		if n.Kind == sexp.Quote {
			return
		}
		if n.Kind != sexp.List || n.Prefix != "" {
			return
		}
		if n.IsList("quote") || n.IsList("quasiquote") {
			return
		}
		forms := n.Forms()
		if len(forms) == 2 && isOSTarget(forms[1]) {
			if steps, ok := transformSteps(forms[0]); ok {
				sites = append(sites, transformSite{doc: doc, wrapper: n, operand: forms[1], steps: steps})
				return
			}
		}
		for _, child := range forms {
			walk(child)
		}
	}
	for _, form := range doc.src.Root.Forms() {
		walk(form)
	}
	return sites
}

func isOSTarget(n *sexp.Node) bool {
	if n.Kind == sexp.Symbol {
		return true
	}
	return n.Kind == sexp.List && n.Prefix == "" && n.IsList("operating-system")
}

func transformSteps(first *sexp.Node) ([]*sexp.Node, bool) {
	if first.Kind != sexp.List || first.Prefix != "" {
		return nil, false
	}
	if first.IsList("compose") {
		forms := first.Forms()
		if len(forms) < 2 {
			return nil, true
		}
		return forms[1:], true
	}
	if strings.HasPrefix(first.Head(), "nonguix-transformation-") {
		return []*sexp.Node{first}, true
	}
	return nil, false
}

func (tp *transformPlan) expandSite(site transformSite) error {
	targetDoc, os, err := tp.resolveTarget(site)
	if err != nil {
		return err
	}
	if inheritField(os) != nil && !tp.flatten {
		return fmt.Errorf("%s: 变换目标仍含 (inherit …)，先加 --flatten-inherit 或手工展平", targetDoc.rel)
	}
	if len(site.steps) == 0 {
		return fmt.Errorf("%s: compose 没有任何变换步骤", site.doc.rel)
	}
	for _, step := range site.steps {
		if err := tp.applyTransform(targetDoc, os, step); err != nil {
			return err
		}
	}
	batch := tp.batch(site.doc)
	if site.wrapper.Start != site.operand.Start {
		batch.edits = append(batch.edits, textEdit{site.wrapper.Start, site.operand.Start, nil})
	}
	if site.operand.End != site.wrapper.End {
		batch.edits = append(batch.edits, textEdit{site.operand.End, site.wrapper.End, nil})
	}
	batch.plan(fmt.Sprintf("%s: 展开 %s", site.doc.rel, strings.Join(stepNames(site.steps), " + ")))
	return nil
}

func stepNames(steps []*sexp.Node) []string {
	names := make([]string, 0, len(steps))
	for _, step := range steps {
		names = append(names, step.Head())
	}
	return names
}

func (tp *transformPlan) resolveTarget(site transformSite) (*repoDoc, *sexp.Node, error) {
	if site.operand.Kind == sexp.List {
		return site.doc, site.operand, nil
	}
	defs, err := findDefines(tp.docs, site.operand.Text)
	if err != nil {
		return nil, nil, err
	}
	if len(defs) != 1 {
		return nil, nil, fmt.Errorf("%s: 符号 %s 应恰好有一个顶层 define，找到 %d 个", site.doc.rel, site.operand.Text, len(defs))
	}
	value := defs[0].value
	if value == nil || value.Kind != sexp.List || value.Prefix != "" || !value.IsList("operating-system") {
		return nil, nil, fmt.Errorf("%s: %s 的值不是字面 (operating-system …)，无法机械展开", defs[0].doc.rel, site.operand.Text)
	}
	if inheritField(value) != nil && !tp.flatten {
		return nil, nil, fmt.Errorf("%s: %s 仍含 (inherit …)，先加 --flatten-inherit 展平单层继承", defs[0].doc.rel, site.operand.Text)
	}
	return defs[0].doc, value, nil
}

func findDefines(docs *repoDocs, name string) ([]defineSite, error) {
	var out []defineSite
	for _, rel := range docs.order {
		doc := docs.byName[rel]
		for _, form := range doc.src.Root.Forms() {
			got, ok := form.DefineName()
			if !ok || got != name {
				continue
			}
			forms := form.Forms()
			if !form.IsList("define") || form.Prefix != "" || len(forms) != 3 || forms[1].Kind != sexp.Symbol {
				return nil, fmt.Errorf("%s: define %s 的形状不是 (define %s VALUE)", rel, name, name)
			}
			out = append(out, defineSite{doc: doc, def: form, value: forms[2]})
		}
	}
	return out, nil
}

func (tp *transformPlan) expansion(doc *repoDoc, os *sexp.Node) *osExpansion {
	if exp, ok := tp.expansions[os]; ok {
		return exp
	}
	exp := &osExpansion{doc: doc, os: os, fieldValues: map[string]string{}, serviceKeys: map[string]bool{}}
	tp.expansions[os] = exp
	tp.expandSeq = append(tp.expandSeq, exp)
	return exp
}

// addField records one operating-system field unless the record already sets
// it. An existing field wins and the conflict is printed, never silently
// overwritten.
func (tp *transformPlan) addField(doc *repoDoc, os *sexp.Node, name, value string) (bool, error) {
	if existing := directField(os, name); existing != nil {
		tp.notes = append(tp.notes, fmt.Sprintf("%s: 目标记录已有 (%s …)，保留原字段，不覆写为 %s", doc.rel, name, value))
		return false, nil
	}
	if inherited := tp.inheritedField(os, name); inherited != nil {
		tp.notes = append(tp.notes, fmt.Sprintf("%s: 目标记录经 inherit 获得 (%s …)，展平后保留原字段，不覆写为 %s", doc.rel, name, value))
		return false, nil
	}
	exp := tp.expansion(doc, os)
	if old, ok := exp.fieldValues[name]; ok {
		if old != value {
			return false, fmt.Errorf("%s: 多个变换对 (%s …) 给出冲突值 %q 与 %q", doc.rel, name, old, value)
		}
		return false, nil
	}
	exp.fieldValues[name] = value
	exp.fields = append(exp.fields, fmt.Sprintf("(%s %s)", name, value))
	return true, nil
}

func (tp *transformPlan) inheritedField(os *sexp.Node, name string) *sexp.Node {
	if !tp.flatten {
		return nil
	}
	inherit := inheritField(os)
	if inherit == nil {
		return nil
	}
	forms := inherit.Forms()
	if len(forms) != 2 || forms[1].Kind != sexp.Symbol {
		return nil
	}
	defs, err := findDefines(tp.docs, forms[1].Text)
	if err != nil || len(defs) != 1 || defs[0].value == nil {
		return nil
	}
	return directField(defs[0].value, name)
}

func (tp *transformPlan) addService(doc *repoDoc, os *sexp.Node, key, text, comment string) bool {
	exp := tp.expansion(doc, os)
	if exp.serviceKeys[key] {
		return false
	}
	exp.serviceKeys[key] = true
	exp.services = append(exp.services, text)
	if comment != "" {
		exp.serviceComment = append(exp.serviceComment, comment)
	}
	return true
}

func (tp *transformPlan) applyTransform(doc *repoDoc, os *sexp.Node, step *sexp.Node) error {
	head := step.Head()
	args, order, err := keywordArgs(step)
	if err != nil {
		return fmt.Errorf("%s: %s: %w", doc.rel, head, err)
	}
	switch head {
	case "nonguix-transformation-linux":
		return tp.expandLinux(doc, os, args, order)
	case "nonguix-transformation-guix":
		return tp.expandGuix(doc, os, args, order)
	case "nonguix-transformation-nvidia":
		if len(order) > 0 {
			return fmt.Errorf("%s: nonguix-transformation-nvidia 暂不支持机械展开，参数 %s 需手工迁移（不捏造 nvidia-service-type 之外的符号）", doc.rel, strings.Join(order, ", "))
		}
		return fmt.Errorf("%s: nonguix-transformation-nvidia 暂不支持机械展开：NVIDIA 驱动服务与内核模块需按 nonguix 文档手工迁移", doc.rel)
	default:
		return fmt.Errorf("%s: 不支持的 Nonguix 变换 %s（当前支持 nonguix-transformation-linux、nonguix-transformation-guix）", doc.rel, head)
	}
}

func keywordArgs(n *sexp.Node) (map[string]*sexp.Node, []string, error) {
	forms := n.Forms()
	args := map[string]*sexp.Node{}
	var order []string
	for i := 1; i < len(forms); i += 2 {
		key := forms[i]
		if key.Kind != sexp.Symbol || !strings.HasPrefix(key.Text, "#:") {
			return nil, nil, fmt.Errorf("参数 %q 不是关键字", strings.TrimSpace(key.Text))
		}
		if i+1 >= len(forms) {
			return nil, nil, fmt.Errorf("关键字 %s 缺少值", key.Text)
		}
		if _, dup := args[key.Text]; dup {
			return nil, nil, fmt.Errorf("关键字 %s 重复", key.Text)
		}
		args[key.Text] = forms[i+1]
		order = append(order, key.Text)
	}
	return args, order, nil
}

func (tp *transformPlan) expandLinux(doc *repoDoc, os *sexp.Node, args map[string]*sexp.Node, order []string) error {
	for _, key := range order {
		switch key {
		case "#:linux", "#:firmware", "#:initrd", "#:linux-firmware?":
		default:
			return fmt.Errorf("%s: nonguix-transformation-linux 不支持参数 %s", doc.rel, key)
		}
	}
	linux, initrd := "linux", "microcode-initrd"
	_, customLinux := args["#:linux"]
	_, customInitrd := args["#:initrd"]
	if value, ok := args["#:linux"]; ok {
		linux = nodeText(doc.data, value)
	}
	if value, ok := args["#:initrd"]; ok {
		initrd = nodeText(doc.data, value)
	}
	firmware := ""
	if value, ok := args["#:firmware"]; ok {
		if _, both := args["#:linux-firmware?"]; both {
			return fmt.Errorf("%s: #:firmware 与 #:linux-firmware? 不能同时给出", doc.rel)
		}
		firmware = nodeText(doc.data, value)
	} else {
		enable := true
		if value, ok := args["#:linux-firmware?"]; ok {
			switch value.Text {
			case "#t", "#true":
			case "#f", "#false":
				enable = false
			default:
				return fmt.Errorf("%s: #:linux-firmware? 只接受 #t 或 #f，收到 %s", doc.rel, nodeText(doc.data, value))
			}
		}
		if enable {
			firmware = "(cons* linux-firmware %base-firmware)"
		}
	}
	added, err := tp.addField(doc, os, "kernel", linux)
	if err != nil {
		return err
	}
	if added && !customLinux {
		tp.batch(doc).needModule("(nongnu packages linux)")
	}
	added, err = tp.addField(doc, os, "initrd", initrd)
	if err != nil {
		return err
	}
	if added && !customInitrd {
		tp.batch(doc).needModule("(nongnu system linux-initrd)")
	}
	if firmware != "" {
		added, err = tp.addField(doc, os, "firmware", firmware)
		if err != nil {
			return err
		}
		if added && firmware == "(cons* linux-firmware %base-firmware)" {
			tp.batch(doc).needModule("(nongnu packages linux)")
		}
	}
	return nil
}

func (tp *transformPlan) expandGuix(doc *repoDoc, os *sexp.Node, args map[string]*sexp.Node, order []string) error {
	for _, key := range order {
		switch key {
		case "#:guix-source?", "#:substitute-urls", "#:signing-key":
		default:
			return fmt.Errorf("%s: nonguix-transformation-guix 不支持参数 %s", doc.rel, key)
		}
	}
	if value, ok := args["#:guix-source?"]; ok {
		if value.Text != "#f" && value.Text != "#false" {
			return fmt.Errorf("%s: #:guix-source? %s 暂不支持机械展开，请手工迁移", doc.rel, nodeText(doc.data, value))
		}
	}
	urls := "(cons* \"https://substitutes.nonguix.org\" %default-substitute-urls)"
	if value, ok := args["#:substitute-urls"]; ok {
		urls = "(append (list \"https://substitutes.nonguix.org\") " + nodeText(doc.data, value) + ")"
	}
	keyField, comment := "", ""
	if value, ok := args["#:signing-key"]; ok {
		key := nodeText(doc.data, value)
		if value.Kind == sexp.String {
			key = "(local-file " + key + ")"
		}
		keyField = "\n                 (authorized-keys\n                  (cons* " + key + " %default-authorized-guix-keys))"
	} else {
		comment = ";; TODO: 补充 Nonguix 签名公钥后加入 authorized-keys"
	}
	service := "(simple-service 'nonguix-substitutes guix-service-type\n" +
		"                (guix-extension\n" +
		"                 (substitute-urls\n" +
		"                  " + urls + ")" + keyField + "))"
	if tp.addService(doc, os, "nonguix-substitutes", service, comment) {
		tp.batch(doc).needModule("(gnu services base)")
		tp.batch(doc).needModule("(guix store)")
	}
	return nil
}

func (tp *transformPlan) flattenInherits(doc *repoDoc) error {
	for _, os := range operatingSystems(doc.src.Root) {
		inherit := inheritField(os)
		if inherit == nil {
			continue
		}
		forms := inherit.Forms()
		if len(forms) != 2 || forms[1].Kind != sexp.Symbol {
			return fmt.Errorf("%s: (inherit …) 的参数不是单个符号", doc.rel)
		}
		name := forms[1].Text
		defs, err := findDefines(tp.docs, name)
		if err != nil {
			return err
		}
		if len(defs) != 1 {
			return fmt.Errorf("%s: inherit 的父记录 %s 应恰好有一个 define，找到 %d 个", doc.rel, name, len(defs))
		}
		parent := defs[0]
		if parent.value == nil || !parent.value.IsList("operating-system") {
			return fmt.Errorf("%s: 父记录 %s 不是字面 (operating-system …)", parent.doc.rel, name)
		}
		if nested := inheritField(parent.value); nested != nil {
			return fmt.Errorf("%s: 父记录 %s 自身仍含 (inherit …)，只能单层展平；请先逐层展平它", parent.doc.rel, name)
		}
		childHeads := map[string]bool{}
		for _, field := range os.Forms()[1:] {
			if head := field.Head(); head != "" {
				childHeads[head] = true
			}
		}
		var copied []string
		for _, field := range parent.value.Forms()[1:] {
			head := field.Head()
			if head == "inherit" || head == "" || childHeads[head] {
				continue
			}
			text := string(parent.doc.data[field.Start:field.End])
			copied = append(copied, text)
			if strings.Contains(text, "(local-file") && parent.doc.rel != doc.rel {
				tp.notes = append(tp.notes, fmt.Sprintf("%s: 从 %s 复制含 local-file 的字段，相对路径将按新文件目录解析，需核对", doc.rel, parent.doc.rel))
			}
		}
		if parent.doc.rel != doc.rel {
			tp.notes = append(tp.notes, fmt.Sprintf("%s: 跨文件展平 inherit %s（来自 %s），可能需要补入父文件用到的模块导入", doc.rel, name, parent.doc.rel))
		}
		tp.replaceInherit(doc, inherit, copied)
		tp.summary = append(tp.summary, fmt.Sprintf("%s: 展平 (inherit %s)，复制 %d 个字段", doc.rel, name, len(copied)))
	}
	return nil
}

func (tp *transformPlan) replaceInherit(doc *repoDoc, inherit *sexp.Node, copied []string) {
	batch := tp.batch(doc)
	data := doc.data
	start, end := inherit.Start, inherit.End
	lineStartPos := lineStart(data, start)
	lineEndPos := end
	for lineEndPos < len(data) && data[lineEndPos] != '\n' {
		lineEndPos++
	}
	if lineEndPos < len(data) {
		lineEndPos++
	}
	if len(bytes.TrimSpace(data[lineStartPos:start])) == 0 && len(bytes.TrimSpace(data[end:lineEndPos])) == 0 {
		indent := string(data[lineStartPos:start])
		var text strings.Builder
		for _, field := range copied {
			text.WriteString(indent + field + "\n")
		}
		batch.edits = append(batch.edits, textEdit{lineStartPos, lineEndPos, []byte(text.String())})
		return
	}
	batch.edits = append(batch.edits, textEdit{start, end, []byte(strings.Join(copied, " "))})
}

func operatingSystems(n *sexp.Node) []*sexp.Node {
	var out []*sexp.Node
	var walk func(*sexp.Node)
	walk = func(n *sexp.Node) {
		if n.Kind == sexp.Quote {
			return
		}
		if n.Kind == sexp.List && n.Prefix == "" {
			if n.IsList("quote") || n.IsList("quasiquote") {
				return
			}
			if n.IsList("operating-system") {
				out = append(out, n)
			}
		}
		for _, child := range n.Children {
			walk(child)
		}
	}
	walk(n)
	return out
}

func inheritField(os *sexp.Node) *sexp.Node {
	for _, field := range os.Forms()[1:] {
		if field.IsList("inherit") && field.Prefix == "" {
			return field
		}
	}
	return nil
}

func directField(os *sexp.Node, name string) *sexp.Node {
	for _, field := range os.Forms()[1:] {
		if field.Kind == sexp.List && field.Prefix == "" && field.Head() == name {
			return field
		}
	}
	return nil
}

func nodeText(data []byte, n *sexp.Node) string {
	return string(data[n.Start:n.End])
}

// changes finalizes expansions and batches into whole-file replacements.
func (tp *transformPlan) changes() ([]config.Change, error) {
	for _, exp := range tp.expandSeq {
		batch := tp.batch(exp.doc)
		if len(exp.fields) > 0 {
			indent := fieldIndent(exp.doc.data, exp.os)
			var text strings.Builder
			for _, field := range exp.fields {
				text.WriteString("\n" + indent + field)
			}
			batch.insert(exp.os.Close, text.String())
		}
		if len(exp.services) > 0 {
			services := directField(exp.os, "services")
			if services == nil {
				return nil, fmt.Errorf("%s: 目标记录没有 (services …) 字段，无法插入 Nonguix substitute 配置；请先补一个字面服务集合", exp.doc.rel)
			}
			value := services.Forms()[1]
			text, pos, err := serviceInsertion(exp.doc.data, value, exp.services, exp.serviceComment)
			if err != nil {
				return nil, fmt.Errorf("%s: (services …): %w", exp.doc.rel, err)
			}
			batch.insert(pos, text)
		}
	}
	var changes []config.Change
	for _, rel := range tp.batchOrder {
		batch := tp.batches[rel]
		if err := batch.addImports(); err != nil {
			return nil, err
		}
		positions := make([]int, 0, len(batch.inserts))
		for pos := range batch.inserts {
			positions = append(positions, pos)
		}
		sort.Ints(positions)
		for _, pos := range positions {
			batch.edits = append(batch.edits, textEdit{pos, pos, []byte(strings.Join(batch.inserts[pos], ""))})
		}
		if len(batch.edits) == 0 {
			continue
		}
		after, err := applyEdits(batch.doc.data, batch.edits)
		if err != nil {
			return nil, fmt.Errorf("%s: %w", rel, err)
		}
		if _, err := sexp.Parse(after); err != nil {
			return nil, fmt.Errorf("%s: 展开结果无法解析: %w", rel, err)
		}
		if bytes.Equal(after, batch.doc.data) {
			continue
		}
		changes = append(changes, config.Change{File: rel, Old: batch.doc.data, New: after, Summary: "展开 Nonguix 变换与单层 inherit"})
		for _, note := range batch.notes {
			tp.notes = append(tp.notes, note)
		}
		tp.summary = append(tp.summary, batch.summary...)
	}
	return changes, nil
}

func fieldIndent(data []byte, os *sexp.Node) string {
	for _, field := range os.Forms()[1:] {
		if field.Kind != sexp.List {
			continue
		}
		start := lineStart(data, field.Start)
		if len(bytes.TrimSpace(data[start:field.Start])) == 0 {
			return string(data[start:field.Start])
		}
		break
	}
	return "  "
}

// serviceInsertion finds the list inside a services value that receives the
// new service forms, wrapping an append tail in a fresh (list …) when needed.
func serviceInsertion(data []byte, value *sexp.Node, services []string, comments []string) (string, int, error) {
	cur := value
	wrap := false
	for depth := 0; depth < 8; depth++ {
		if cur.Kind != sexp.List || cur.Prefix != "" {
			return "", 0, fmt.Errorf("服务集合不是字面列表，失败关闭")
		}
		forms := cur.Forms()
		if len(forms) == 0 || forms[0].Kind != sexp.Symbol {
			return "", 0, fmt.Errorf("服务集合形状无法识别，失败关闭")
		}
		switch forms[0].Text {
		case "list":
			indent := itemIndent(data, cur)
			var block strings.Builder
			for _, comment := range comments {
				block.WriteString("\n" + indent + comment)
			}
			for _, service := range services {
				block.WriteString("\n" + indentBlock(service, indent))
			}
			return block.String(), cur.Close, nil
		case "append":
			last := forms[len(forms)-1]
			if last.IsList("list") && last.Prefix == "" {
				cur = last
				continue
			}
			wrap = true
		case "let", "let*":
			cur = forms[len(forms)-1]
			continue
		default:
			return "", 0, fmt.Errorf("服务集合含计算块 %s，失败关闭，请手工迁移", forms[0].Text)
		}
		break
	}
	if !wrap {
		return "", 0, fmt.Errorf("服务集合形状无法识别，失败关闭")
	}
	indent := itemIndent(data, cur)
	var block strings.Builder
	for _, comment := range comments {
		block.WriteString("\n" + indent + comment)
	}
	for _, service := range services {
		block.WriteString("\n" + indent + "(list\n" + indentBlock(service, indent+"  ") + ")")
	}
	return block.String(), cur.Close, nil
}

func itemIndent(data []byte, list *sexp.Node) string {
	forms := list.Forms()
	if len(forms) > 1 {
		start := lineStart(data, forms[1].Start)
		if len(bytes.TrimSpace(data[start:forms[1].Start])) == 0 {
			return string(data[start:forms[1].Start])
		}
	}
	return "    "
}

func indentBlock(text, indent string) string {
	lines := strings.Split(text, "\n")
	for i := range lines {
		lines[i] = indent + lines[i]
	}
	return strings.Join(lines, "\n")
}

func (b *editBatch) addImports() error {
	var missing []string
	for _, module := range b.modules {
		if !hasModuleImport(b.doc, module) {
			missing = append(missing, module)
		}
	}
	if len(missing) == 0 {
		return nil
	}
	var last *sexp.Node
	for _, form := range b.doc.src.Root.Forms() {
		if form.IsList("use-modules") && form.Prefix == "" {
			last = form
		}
	}
	var text string
	pos := 0
	if last != nil {
		pos = last.End
		text = "\n(use-modules " + strings.Join(missing, "\n             ") + ")"
	} else {
		forms := b.doc.src.Root.Forms()
		if len(forms) > 0 {
			pos = lineStart(b.doc.data, forms[0].Start)
		}
		text = "(use-modules " + strings.Join(missing, "\n             ") + ")\n"
	}
	b.edits = append(b.edits, textEdit{pos, pos, []byte(text)})
	b.plan(fmt.Sprintf("%s: 补入 use-modules %s", b.doc.rel, strings.Join(missing, " ")))
	return nil
}

func hasModuleImport(doc *repoDoc, module string) bool {
	want := compactText(module)
	for _, form := range doc.src.Root.Forms() {
		if !form.IsList("use-modules") || form.Prefix != "" {
			continue
		}
		for _, imported := range form.Forms()[1:] {
			if compactText(nodeText(doc.data, imported)) == want {
				return true
			}
		}
	}
	return false
}

func compactText(text string) string {
	return strings.Join(strings.Fields(text), "")
}
