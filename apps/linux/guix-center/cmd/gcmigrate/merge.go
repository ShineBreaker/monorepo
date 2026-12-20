// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// fileSpec describes the merge inside one module file: the target
// collection define (existing, possibly renamed) and the defines absorbed
// into it, in the order the entry assembles them.
type fileSpec struct {
	File       string   `json:"file"`       // repo-relative module file
	Target     string   `json:"target"`     // target define name after the merge
	RenameFrom string   `json:"renameFrom"` // existing define to rename, "" = create new
	Absorb     []string `json:"absorb"`     // defines folded in, in assembly order
}

// textEdit is one byte-range replacement. Edits of one file are applied
// back-to-front so earlier offsets stay valid.
type textEdit struct {
	start, end int
	text       []byte
}

// repoDoc is one parsed file of the configuration repository.
type repoDoc struct {
	rel  string
	data []byte
	src  *sexp.Source
}

// repoDocs is the entry closure of a repository: every entry and every file
// reached through a literal (load "…").
type repoDocs struct {
	root    string
	entries map[string]bool
	order   []string
	byName  map[string]*repoDoc
	notes   []string
}

type entryRequest struct {
	rel      string
	required bool
}

// loadRepoDocs reads the entries and follows literal load forms. Dynamic
// loads are recorded as notes: their files are outside the closure.
func loadRepoDocs(root string, entries []entryRequest) (*repoDocs, error) {
	abs, err := filepath.Abs(root)
	if err != nil {
		return nil, err
	}
	info, err := os.Stat(abs)
	if err != nil {
		return nil, err
	}
	if !info.IsDir() {
		return nil, fmt.Errorf("%s 不是目录", root)
	}
	docs := &repoDocs{
		root:    abs,
		entries: map[string]bool{},
		byName:  map[string]*repoDoc{},
	}
	handle, err := os.OpenRoot(abs)
	if err != nil {
		return nil, err
	}
	defer handle.Close()
	type pending struct{ rel, from string }
	var queue []pending
	for _, entry := range entries {
		rel := filepath.ToSlash(filepath.Clean(entry.rel))
		if !filepath.IsLocal(rel) {
			return nil, fmt.Errorf("入口路径越出仓库: %s", entry.rel)
		}
		docs.entries[rel] = true
		queue = append(queue, pending{rel: rel})
	}
	for len(queue) > 0 {
		item := queue[0]
		queue = queue[1:]
		if _, ok := docs.byName[item.rel]; ok {
			continue
		}
		data, err := handle.ReadFile(item.rel)
		if err != nil {
			if os.IsNotExist(err) {
				required := docs.entries[item.rel]
				for _, entry := range entries {
					if filepath.ToSlash(filepath.Clean(entry.rel)) == item.rel {
						required = entry.required
					}
				}
				if required {
					return nil, fmt.Errorf("读取入口 %s: %w", item.rel, err)
				}
				delete(docs.entries, item.rel)
				continue
			}
			return nil, err
		}
		if imbalance := sexp.Balance(data); len(imbalance) > 0 {
			first := imbalance[0]
			return nil, fmt.Errorf("%s:%d:%d: %s", item.rel, first.Line, first.Col, first.Message)
		}
		src, err := sexp.Parse(data)
		if err != nil {
			return nil, fmt.Errorf("%s: %w", item.rel, err)
		}
		docs.byName[item.rel] = &repoDoc{rel: item.rel, data: data, src: src}
		docs.order = append(docs.order, item.rel)
		var loads func(*sexp.Node)
		loads = func(n *sexp.Node) {
			if n.Kind != sexp.File && n.Kind != sexp.List {
				return
			}
			if n.Kind == sexp.List && n.Prefix != "" {
				return
			}
			if n.IsList("quote") || n.IsList("quasiquote") || n.IsList("load") {
				if n.IsList("load") {
					arg := n.SingleArgument("load")
					if arg == nil {
						return
					}
					if arg.Kind != sexp.String {
						docs.notes = append(docs.notes, fmt.Sprintf("%s: 跳过动态 load %s", item.rel, strings.TrimSpace(string(data[arg.Start:arg.End]))))
						return
					}
					value, ok := arg.Value()
					if !ok {
						return
					}
					rel, err := resolveLoad(docs, item.rel, value)
					if err != nil {
						docs.notes = append(docs.notes, err.Error())
						return
					}
					queue = append(queue, pending{rel: rel, from: item.rel})
				}
				return
			}
			for _, child := range n.Forms() {
				loads(child)
			}
		}
		for _, form := range src.Root.Forms() {
			loads(form)
		}
	}
	return docs, nil
}

// resolveLoad maps a literal load argument to a repo-relative path. Guix
// resolves load against the process working directory (the repo root); a
// file-relative fallback covers entries run from a subdirectory.
func resolveLoad(docs *repoDocs, from, value string) (string, error) {
	if filepath.IsAbs(value) {
		return "", fmt.Errorf("%s: load 使用绝对路径 %s，不在仓库闭包内", from, value)
	}
	candidates := []string{filepath.ToSlash(filepath.Clean(value))}
	if dir := filepath.Dir(from); dir != "." {
		candidates = append(candidates, filepath.ToSlash(filepath.Clean(filepath.Join(dir, value))))
	}
	for _, rel := range candidates {
		if !filepath.IsLocal(rel) {
			continue
		}
		if _, err := os.Stat(filepath.Join(docs.root, filepath.FromSlash(rel))); err == nil {
			return rel, nil
		}
	}
	return "", fmt.Errorf("%s: load 目标 %s 不存在，按仓库根与文件目录均未找到", from, value)
}

// ensure reads one repository file into the closure on demand.
func (d *repoDocs) ensure(rel string) error {
	rel = filepath.ToSlash(filepath.Clean(rel))
	if !filepath.IsLocal(rel) {
		return fmt.Errorf("文件路径越出仓库: %s", rel)
	}
	if _, ok := d.byName[rel]; ok {
		return nil
	}
	data, err := os.ReadFile(filepath.Join(d.root, filepath.FromSlash(rel)))
	if err != nil {
		return err
	}
	src, err := sexp.Parse(data)
	if err != nil {
		return fmt.Errorf("%s: %w", rel, err)
	}
	d.byName[rel] = &repoDoc{rel: rel, data: data, src: src}
	d.order = append(d.order, rel)
	return nil
}

func runMergeDefines(e *env, p parsed) error {
	if len(p.Positional) != 1 {
		return usagef("merge-defines 需要一个仓库路径：gcmigrate merge-defines <repo> [--propose | --spec FILE] [--normalize-docs] [--apply]")
	}
	propose := p.Given("propose")
	specPath := p.Str("spec")
	normalize := p.Given("normalize-docs")
	apply := p.Given("apply")
	if propose && specPath != "" {
		return usagef("--propose 与 --spec 只能选一个")
	}
	if propose && normalize {
		return usagef("--propose 只生成规格，不与 --normalize-docs 组合")
	}
	if !propose && specPath == "" && !normalize {
		return usagef("需要 --propose、--spec FILE 或 --normalize-docs 之一")
	}
	if propose && apply {
		return usagef("--propose 零写入，不接受 --apply")
	}
	docs, err := loadRepoDocs(p.Positional[0], []entryRequest{
		{rel: "config.scm"}, {rel: "home.scm"},
	})
	if err != nil {
		return err
	}
	if len(docs.order) == 0 {
		return fmt.Errorf("仓库中没有 config.scm 或 home.scm 入口")
	}
	for _, note := range docs.notes {
		fmt.Fprintln(e.errOut, "gcmigrate merge-defines:", note)
	}
	if propose {
		specs, err := proposeSpecs(docs)
		if err != nil {
			return err
		}
		return printProposal(e.out, specs)
	}

	pending := map[string][]byte{}
	touched := map[string]bool{}
	if specPath != "" {
		raw, err := os.ReadFile(specPath)
		if err != nil {
			return err
		}
		var specs []fileSpec
		if err := json.Unmarshal(stripJSONComments(raw), &specs); err != nil {
			return fmt.Errorf("规格 JSON 解析失败: %w", err)
		}
		seen := map[string]bool{}
		for _, spec := range specs {
			if seen[spec.File] {
				return fmt.Errorf("同一文件在规格中出现两次: %s", spec.File)
			}
			seen[spec.File] = true
			if err := docs.ensure(spec.File); err != nil {
				return err
			}
			doc := docs.byName[filepath.ToSlash(filepath.Clean(spec.File))]
			after, err := mergeFile(doc.data, spec)
			if err != nil {
				return fmt.Errorf("%s: %w", doc.rel, err)
			}
			if after != nil {
				pending[doc.rel] = after
				touched[doc.rel] = true
			}
		}
		for _, entry := range []string{"config.scm", "home.scm"} {
			doc, ok := docs.byName[entry]
			if !ok {
				continue
			}
			prefix := "lib/system/"
			if entry == "home.scm" {
				prefix = "lib/home/"
			}
			var group []fileSpec
			for _, spec := range specs {
				if strings.HasPrefix(spec.File, prefix) {
					group = append(group, spec)
				}
			}
			if len(group) == 0 {
				continue
			}
			base := doc.data
			if updated, ok := pending[entry]; ok {
				base = updated
			}
			after, err := mergeAssembly(base, group)
			if err != nil {
				return fmt.Errorf("%s: %w", entry, err)
			}
			pending[entry] = after
			touched[entry] = true
		}
	}
	if normalize {
		for _, rel := range append([]string(nil), docs.order...) {
			base := docs.byName[rel].data
			if updated, ok := pending[rel]; ok {
				base = updated
			}
			after, err := normalizeDocs(base)
			if err != nil {
				return fmt.Errorf("%s: %w", rel, err)
			}
			if !bytes.Equal(base, after) {
				pending[rel] = after
				touched[rel] = true
			}
		}
	}

	var changes []config.Change
	for rel := range touched {
		doc := docs.byName[rel]
		before, after := doc.data, pending[rel]
		if bytes.Equal(before, after) {
			continue
		}
		if got, want := serviceMultiset(doc.src.Root, before), serviceMultiset(mustParse(rel, after), after); !sameMultiset(got, want) {
			return fmt.Errorf("%s: 合并前后服务多重集不一致，已中止且未写任何文件", rel)
		}
		changes = append(changes, config.Change{File: rel, Old: before, New: after, Summary: "合并 define 并收敛注释"})
	}
	sort.Slice(changes, func(i, j int) bool { return changes[i].File < changes[j].File })
	return reportChanges(e, docs.root, changes, apply)
}

func mustParse(rel string, data []byte) *sexp.Node {
	src, err := sexp.Parse(data)
	if err != nil {
		panic(fmt.Sprintf("%s: 合并结果无法解析: %v", rel, err))
	}
	return src.Root
}

// reportChanges prints a diff preview or writes the changes atomically.
func reportChanges(e *env, root string, changes []config.Change, apply bool) error {
	if apply {
		if len(changes) == 0 {
			fmt.Fprintln(e.out, "没有需要改写的文件")
			return nil
		}
		if err := config.Write(&config.Repo{Root: root}, changes, nil); err != nil {
			return err
		}
		fmt.Fprintf(e.out, "已写入 %d 个文件\n", len(changes))
		for _, change := range changes {
			fmt.Fprintln(e.out, "  "+change.File)
		}
		return nil
	}
	fmt.Fprintf(e.out, "预演：%d 个文件将变更（未写盘，--apply 落盘）\n", len(changes))
	for _, change := range changes {
		fmt.Fprint(e.out, unifiedDiff(change.File, change.Old, change.New))
	}
	return nil
}

// stripJSONComments removes whole-line // and ;; comments so a proposal
// annotated for humans still parses as spec JSON.
func stripJSONComments(raw []byte) []byte {
	var out bytes.Buffer
	for _, line := range bytes.SplitAfter(raw, []byte("\n")) {
		trimmed := bytes.TrimSpace(line)
		if bytes.HasPrefix(trimmed, []byte("//")) || bytes.HasPrefix(trimmed, []byte(";;")) {
			continue
		}
		out.Write(line)
	}
	return out.Bytes()
}

// printProposal writes the candidate spec with the rule that produced it.
func printProposal(out interface{ Write([]byte) (int, error) }, specs []fileSpec) error {
	if len(specs) == 0 {
		fmt.Fprintln(out, "// 没有可合并的文件：每个文件已收敛为单集合，或只有计算块 define")
		fmt.Fprintln(out, "[]")
		return nil
	}
	fmt.Fprintln(out, "// gcmigrate merge-defines --propose 生成：每个模块文件一个同类型集合，")
	fmt.Fprintln(out, "// absorb 严格按入口 (append …) 的装配出现顺序排列；计算块 define 已跳过。")
	raw, err := json.MarshalIndent(specs, "", "  ")
	if err != nil {
		return err
	}
	_, err = fmt.Fprintln(out, string(raw))
	return err
}

// assemblyOrder lists the define symbols referenced by entry (append …)
// forms, in appearance order, without quoted data.
func assemblyOrder(docs *repoDocs) []string {
	var order []string
	seen := map[string]bool{}
	var scan func(*sexp.Node)
	scan = func(n *sexp.Node) {
		if n.Kind != sexp.File && n.Kind != sexp.List {
			return
		}
		if n.Kind == sexp.List && n.Prefix != "" {
			return
		}
		if n.IsList("quote") || n.IsList("quasiquote") {
			return
		}
		forms := n.Forms()
		for i, child := range forms {
			if n.IsList("append") && i > 0 && child.Kind == sexp.Symbol && !seen[child.Text] {
				seen[child.Text] = true
				order = append(order, child.Text)
			}
			scan(child)
		}
	}
	for _, rel := range docs.order {
		if docs.entries[rel] {
			scan(docs.byName[rel].src.Root)
		}
	}
	return order
}

// proposeSpecs derives one merge per module file from the assembly order.
func proposeSpecs(docs *repoDocs) ([]fileSpec, error) {
	order := assemblyOrder(docs)
	rank := map[string]int{}
	for i, name := range order {
		rank[name] = i
	}
	counts := map[string]int{}
	existing := map[string]bool{}
	for _, rel := range docs.order {
		for _, form := range docs.byName[rel].src.Root.Forms() {
			name, ok := form.DefineName()
			if !ok {
				continue
			}
			counts[name]++
			existing[name] = true
		}
	}
	type candidate struct {
		name string
		def  *sexp.Node
		rank int
		body *sexp.Node
	}
	byFile := map[string][]candidate{}
	for _, rel := range docs.order {
		if docs.entries[rel] {
			continue
		}
		for _, form := range docs.byName[rel].src.Root.Forms() {
			name, ok := form.DefineName()
			if !ok || counts[name] != 1 {
				continue
			}
			r, assembled := rank[name]
			if !assembled {
				continue
			}
			body := bodyList(form)
			if body == nil || !isCollectionList(body) {
				continue
			}
			byFile[rel] = append(byFile[rel], candidate{name: name, def: form, rank: r, body: body})
		}
	}
	var specs []fileSpec
	for _, rel := range docs.order {
		cands := byFile[rel]
		if len(cands) < 2 {
			continue
		}
		sort.SliceStable(cands, func(i, j int) bool { return cands[i].rank < cands[j].rank })
		adjacent := true
		for i := 1; i < len(cands); i++ {
			if cands[i].rank != cands[0].rank+i {
				adjacent = false
				break
			}
		}
		if !adjacent {
			// 装配项被其他文件的符号隔开，合并会移动无关条目，跳过。
			continue
		}
		best := 0
		for i := 1; i < len(cands); i++ {
			if len(cands[i].body.Forms()) > len(cands[best].body.Forms()) {
				best = i
			}
		}
		target, renameFrom := "", ""
		if len(cands[best].body.Forms()) > 2 {
			target, renameFrom = cands[best].name, cands[best].name
		} else {
			target = deriveTargetName(rel, existing)
		}
		var absorb []string
		for _, cand := range cands {
			if renameFrom != "" && cand.name == renameFrom {
				continue
			}
			absorb = append(absorb, cand.name)
		}
		if len(absorb) == 0 {
			continue
		}
		specs = append(specs, fileSpec{File: rel, Target: target, RenameFrom: renameFrom, Absorb: absorb})
	}
	return specs, nil
}

// isCollectionList accepts a literal list of service entries or package
// values. A list of strings, an alist or a mixed block is not a collection and
// stays out of the proposal.
func isCollectionList(lst *sexp.Node) bool {
	items := lst.Forms()[1:]
	if len(items) == 0 {
		return false
	}
	for _, item := range items {
		switch item.Kind {
		case sexp.Symbol:
			// 包变量或包名。
		case sexp.List:
			switch item.Head() {
			case "service", "simple-service", "udev-rules-service", "extra-special-file",
				"shepherd-service", "shepherd-timer",
				"specifications->packages", "append", "list":
			default:
				return false
			}
		default:
			return false
		}
	}
	return true
}

// deriveTargetName names a new collection from the module file, keeping the
// repository's %system-/ %home- convention and avoiding existing defines.
func deriveTargetName(rel string, existing map[string]bool) string {
	domain := ""
	switch {
	case strings.HasPrefix(rel, "lib/system/"):
		domain = "system"
	case strings.HasPrefix(rel, "lib/home/"):
		domain = "home"
	}
	base := strings.TrimSuffix(filepath.Base(rel), ".scm")
	var target string
	if domain == "" {
		target = "%" + base + "-services"
	} else if base == "services" {
		target = "%" + domain + "-services"
	} else {
		target = "%" + domain + "-" + base + "-services"
	}
	for existing[target] {
		target += "-group"
	}
	return target
}

// topDefine finds the unique top-level (define NAME …) form.
func topDefine(root *sexp.Node, name string) *sexp.Node {
	var match *sexp.Node
	for _, child := range root.Forms() {
		if got, ok := child.DefineName(); !ok || got != name {
			continue
		}
		forms := child.Forms()
		if match != nil || !child.IsList("define") || child.Prefix != "" || len(forms) != 3 || forms[1].Kind != sexp.Symbol {
			return nil
		}
		match = child
	}
	return match
}

// bodyList returns the (list …) node that forms the define's value, or nil
// when the body is a computed block.
func bodyList(def *sexp.Node) *sexp.Node {
	forms := def.Forms()
	if len(forms) == 3 && forms[2].IsList("list") && forms[2].Prefix == "" {
		return forms[2]
	}
	return nil
}

// insertionPoint locates where absorbed items join the target define's body.
// Plain (list …) bodies and let/let* bodies ending in a list insert into that
// list. An append whose last argument is itself a list extends it; otherwise
// the items go into a fresh (list …) appended as the final argument
// (wrap=true), which preserves the original assembly order exactly.
func insertionPoint(def *sexp.Node) (node *sexp.Node, wrap bool) {
	vals := def.Forms()
	if len(vals) < 3 {
		return nil, false
	}
	cur := vals[2]
	for depth := 0; depth < 8; depth++ {
		if cur.Kind != sexp.List || cur.Prefix != "" {
			return nil, false
		}
		inner := cur.Forms()
		if len(inner) == 0 {
			return nil, false
		}
		head := inner[0]
		if head.Kind != sexp.Symbol {
			return nil, false
		}
		switch head.Text {
		case "list":
			return cur, false
		case "append":
			last := inner[len(inner)-1]
			if last.IsList("list") && last.Prefix == "" {
				return last, false
			}
			return cur, true
		case "let", "let*":
			cur = inner[len(inner)-1]
		default:
			return nil, false
		}
	}
	return nil, false
}

func lineStart(data []byte, pos int) int {
	for pos > 0 && data[pos-1] != '\n' {
		pos--
	}
	return pos
}

// mergeFile performs the merge inside one module file and returns the new
// bytes, or nil when nothing changed.
func mergeFile(data []byte, spec fileSpec) ([]byte, error) {
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, err
	}
	var edits []textEdit
	var targetDef *sexp.Node
	if spec.RenameFrom != "" {
		targetDef = topDefine(src.Root, spec.RenameFrom)
		if targetDef == nil {
			return nil, fmt.Errorf("目标集合 %s 不存在", spec.RenameFrom)
		}
	}
	target, err := sexp.Parse([]byte(spec.Target))
	if err != nil || len(target.Root.Forms()) != 1 || target.Root.Forms()[0].Kind != sexp.Symbol || target.Root.Forms()[0].Text != spec.Target {
		return nil, fmt.Errorf("目标名无效: %q", spec.Target)
	}
	if spec.Target != spec.RenameFrom && src.Root.Define(spec.Target) != nil {
		return nil, fmt.Errorf("目标名已存在: %s", spec.Target)
	}
	if targetDef == nil && len(spec.Absorb) == 0 {
		return nil, fmt.Errorf("新集合没有吸收项")
	}
	firstEdit := -1
	var items strings.Builder
	seen := map[string]bool{spec.Target: true, spec.RenameFrom: true}
	for _, name := range spec.Absorb {
		if seen[name] {
			return nil, fmt.Errorf("吸收名重复或与目标重叠: %s", name)
		}
		seen[name] = true
		def := topDefine(src.Root, name)
		if def == nil {
			return nil, fmt.Errorf("被吸收 define %s 不存在", name)
		}
		lst := bodyList(def)
		if lst == nil {
			return nil, fmt.Errorf("%s 的体不是字面 (list …)，失败关闭", name)
		}
		doc := src.Root.LeadingComments(def, func(text string) bool { return strings.HasPrefix(text, ";;") })
		if len(lst.Forms()) < 2 {
			return nil, fmt.Errorf("%s 的 list 为空", name)
		}
		for _, comment := range doc {
			// ;;; 集合文档被吸收后降为条目文档：只留一个分号再补条目前缀。
			line := strings.TrimPrefix(comment.Text, ";;")
			line = strings.TrimPrefix(line, ";")
			line = strings.TrimPrefix(line, " ")
			items.WriteString("\n    ;;")
			if line != "" {
				items.WriteString(" " + line)
			}
		}
		items.WriteString("\n    ")
		items.WriteString(listBody(data, lst))
		start, end := lineRange(data, def)
		if len(doc) > 0 {
			start = lineStart(data, doc[0].Start)
		}
		edits = append(edits, textEdit{start, end, nil})
		if firstEdit < 0 || start < edits[firstEdit].start {
			firstEdit = len(edits) - 1
		}
	}

	// 目标集合的插入/创建。
	if targetDef != nil {
		lst, wrap := insertionPoint(targetDef)
		if lst == nil {
			return nil, fmt.Errorf("目标集合 %s 找不到可插入的位置，需手工决策", spec.Target)
		}
		if spec.RenameFrom != spec.Target {
			nameNode := targetDef.Forms()[1]
			edits = append(edits, textEdit{nameNode.Start, nameNode.End, []byte(spec.Target)})
		}
		text := items.String()
		if wrap && text != "" {
			text = "\n   (list" + text + ")"
		}
		edits = append(edits, textEdit{lst.Close, lst.Close, []byte(text)})
	} else {
		edits[firstEdit].text = []byte("(define " + spec.Target + "\n  (list" + items.String() + "))\n")
	}

	out, err := applyEdits(data, edits)
	if err != nil {
		return nil, err
	}
	parsed, err := sexp.Parse(out)
	if err != nil {
		return nil, err
	}
	for _, name := range spec.Absorb {
		if parsed.Root.Define(name) != nil {
			return nil, fmt.Errorf("合并后 %s 的定义仍在", name)
		}
	}
	if topDefine(parsed.Root, spec.Target) == nil {
		return nil, fmt.Errorf("合并后目标集合 %s 不存在", spec.Target)
	}
	return out, nil
}

// lineRange includes leading indentation and the newline only when those
// bytes contain no other form or trailing comment.
func lineRange(data []byte, n *sexp.Node) (int, int) {
	start, end := lineStart(data, n.Start), n.End
	if len(bytes.TrimSpace(data[start:n.Start])) != 0 {
		start = n.Start
	}
	tail := data[end:]
	if i := bytes.IndexByte(tail, '\n'); i >= 0 && len(bytes.TrimSpace(tail[:i])) == 0 {
		end += i + 1
	}
	return start, end
}

// listBody retains each form verbatim. Layout between items may change, but a
// newline in a string, here-document or block comment belongs to the item's
// source.
func listBody(data []byte, lst *sexp.Node) string {
	rest := lst.Children
	head := lst.Forms()[0]
	for len(rest) > 0 && rest[0].Start < head.End {
		rest = rest[1:]
	}
	for len(rest) > 0 && rest[0].Kind == sexp.Whitespace {
		rest = rest[1:]
	}
	for len(rest) > 0 && rest[len(rest)-1].Kind == sexp.Whitespace {
		rest = rest[:len(rest)-1]
	}
	var text strings.Builder
	for _, n := range rest {
		if n.Kind == sexp.Whitespace && strings.Contains(n.Text, "\n") {
			text.WriteString(strings.Repeat("\n", strings.Count(n.Text, "\n")) + "    ")
		} else {
			text.Write(data[n.Start:n.End])
		}
	}
	if last := rest[len(rest)-1]; last.Kind == sexp.Comment && strings.HasPrefix(last.Text, ";") {
		text.WriteByte('\n')
	}
	return text.String()
}

func applyEdits(data []byte, edits []textEdit) ([]byte, error) {
	sort.SliceStable(edits, func(i, j int) bool {
		if edits[i].start != edits[j].start {
			return edits[i].start < edits[j].start
		}
		// 同一偏移先插入再替换，避免替换先推进 pos 后插入越界。
		return edits[i].end < edits[j].end
	})
	var out bytes.Buffer
	pos := 0
	for _, e := range edits {
		if e.start < pos || e.end < e.start || e.end > len(data) {
			return nil, fmt.Errorf("编辑区间重叠或越界: %d..%d", e.start, e.end)
		}
		out.Write(data[pos:e.start])
		out.Write(e.text)
		pos = e.end
	}
	out.Write(data[pos:])
	return out.Bytes(), nil
}

// mergeAssembly folds adjacent append arguments together. Only adjacent
// arguments can move without disturbing unrelated services; quoted data is
// ignored and every name must occur exactly once.
func mergeAssembly(data []byte, specs []fileSpec) ([]byte, error) {
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, err
	}
	type argument struct {
		node, parent *sexp.Node
		index        int
	}
	byName := map[string][]argument{}
	var scan func(*sexp.Node)
	scan = func(n *sexp.Node) {
		if n.Kind != sexp.File && (n.Kind != sexp.List || n.Prefix != "" || n.IsList("quote") || n.IsList("quasiquote")) {
			return
		}
		forms := n.Forms()
		for i, child := range forms {
			if n.IsList("append") && i > 0 && child.Kind == sexp.Symbol {
				byName[child.Text] = append(byName[child.Text], argument{child, n, i})
			}
			scan(child)
		}
	}
	scan(src.Root)
	var edits []textEdit
	for _, spec := range specs {
		names := spec.Absorb
		if spec.RenameFrom != "" {
			names = append([]string{spec.RenameFrom}, names...)
		}
		var first argument
		for i, name := range names {
			refs := byName[name]
			if len(refs) != 1 {
				return nil, fmt.Errorf("需要唯一的 append 装配项 %s，找到 %d 处", name, len(refs))
			}
			ref := refs[0]
			if i == 0 {
				first = ref
				if name != spec.Target {
					edits = append(edits, textEdit{ref.node.Start, ref.node.End, []byte(spec.Target)})
				}
				continue
			}
			if ref.parent != first.parent || ref.index != first.index+i {
				return nil, fmt.Errorf("装配项 %s 未按规格相邻排列", name)
			}
			start, end := lineRange(data, ref.node)
			edits = append(edits, textEdit{start, end, nil})
		}
	}
	out, err := applyEdits(data, edits)
	if err != nil {
		return nil, err
	}
	if _, err := sexp.Parse(out); err != nil {
		return nil, err
	}
	return out, nil
}

// normalizeDocs applies the STRUCTURE §4 comment contract: a ;; block directly
// above a top-level define becomes ;;;, and a ;;; line directly above a
// (list …) item becomes ;;. Only comment bytes change; the token stream is
// compared afterwards.
func normalizeDocs(data []byte) ([]byte, error) {
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, err
	}
	var edits []textEdit
	for _, form := range src.Root.Forms() {
		if _, ok := form.DefineName(); ok {
			edits = append(edits, promoteDefineDocs(data, src.Root.LeadingComments(form, nil))...)
		}
		collectItemDocEdits(data, form, &edits)
	}
	if len(edits) == 0 {
		return data, nil
	}
	out, err := applyEdits(data, edits)
	if err != nil {
		return nil, err
	}
	after, err := sexp.Parse(out)
	if err != nil {
		return nil, err
	}
	if !slices.Equal(tokenStream(src.Root, data), tokenStream(after.Root, out)) {
		return nil, fmt.Errorf("注释规整改变了代码 token，已拒绝")
	}
	return out, nil
}

func promoteDefineDocs(data []byte, doc []*sexp.Node) []textEdit {
	if len(doc) == 0 {
		return nil
	}
	for _, comment := range doc {
		if strings.HasPrefix(comment.Text, ";;;") {
			return nil
		}
	}
	var edits []textEdit
	for _, comment := range doc {
		if strings.HasPrefix(comment.Text, ";;") {
			edits = append(edits, textEdit{comment.Start, comment.Start + 2, []byte(";;;")})
		}
	}
	return edits
}

func collectItemDocEdits(data []byte, n *sexp.Node, edits *[]textEdit) {
	if n.Kind == sexp.Quote {
		return
	}
	if n.Kind == sexp.List && n.Prefix == "" {
		if n.IsList("quote") || n.IsList("quasiquote") {
			return
		}
		if n.IsList("list") {
			forms := n.Forms()
			for _, item := range forms[1:] {
				if item.Kind == sexp.Comment || item.Kind == sexp.Whitespace {
					continue
				}
				for _, comment := range n.LeadingComments(item, nil) {
					if !strings.HasPrefix(comment.Text, ";;;") || strings.HasPrefix(comment.Text, ";;;;") {
						continue
					}
					rest := strings.TrimSpace(strings.TrimPrefix(comment.Text, ";;;"))
					if strings.HasPrefix(rest, "---") || strings.HasPrefix(rest, "===") {
						continue
					}
					*edits = append(*edits, textEdit{comment.Start, comment.Start + 3, []byte(";;")})
				}
			}
		}
	}
	for _, child := range n.Forms() {
		collectItemDocEdits(data, child, edits)
	}
}

// tokenStream flattens every non-trivia token with its structure. Comments and
// whitespace are absent, so a comment-only edit must leave it equal.
func tokenStream(n *sexp.Node, data []byte) []string {
	var out []string
	var walk func(*sexp.Node)
	walk = func(n *sexp.Node) {
		switch n.Kind {
		case sexp.File:
			for _, child := range n.Children {
				walk(child)
			}
		case sexp.Whitespace, sexp.Comment:
			return
		case sexp.List:
			out = append(out, fmt.Sprintf("list:%s:%c:%c", n.Prefix, data[n.Open], data[n.Close]))
			for _, child := range n.Children {
				walk(child)
			}
		case sexp.Quote:
			out = append(out, "quote:"+n.Prefix)
			for _, child := range n.Children {
				walk(child)
			}
		default:
			out = append(out, fmt.Sprintf("atom:%d:%s", n.Kind, n.Text))
		}
	}
	walk(n)
	return out
}

// serviceMultiset counts (head, name/type) of every service form in a file, at
// host-code depth only, so a merge cannot duplicate or drop one silently.
func serviceMultiset(root *sexp.Node, data []byte) map[string]int {
	out := map[string]int{}
	var walk func(*sexp.Node, int)
	walk = func(n *sexp.Node, depth int) {
		if n.Kind == sexp.List && depth == 0 {
			switch {
			case n.IsList("quote"), n.IsList("quasiquote"):
				for _, child := range n.Forms()[1:] {
					walk(child, depth+1)
				}
				return
			case n.IsList("unquote"), n.IsList("unquote-splicing"):
				next := depth
				if next > 0 {
					next--
				}
				for _, child := range n.Forms()[1:] {
					walk(child, next)
				}
				return
			}
		}
		if n.Kind == sexp.Quote {
			next := depth
			switch n.Prefix {
			case "'", "`", "#~", "#$", "#$@", "$#":
				next++
			case ",", ",@":
				if next > 0 {
					next--
				}
			}
			for _, child := range n.Children {
				walk(child, next)
			}
			return
		}
		if n.Kind == sexp.List && depth == 0 {
			if key := serviceKey(n, data); key != "" {
				out[key]++
			}
		}
		for _, child := range n.Children {
			walk(child, depth)
		}
	}
	walk(root, 0)
	return out
}

func serviceKey(n *sexp.Node, data []byte) string {
	forms := n.Forms()
	if len(forms) == 0 || forms[0].Kind != sexp.Symbol || n.Prefix != "" {
		return ""
	}
	head := forms[0].Text
	arg := func(i int) string {
		if i >= len(forms) {
			return ""
		}
		return strings.Join(strings.Fields(string(data[forms[i].Start:forms[i].End])), " ")
	}
	switch head {
	case "service":
		return head + " " + arg(1)
	case "simple-service":
		return head + " " + arg(1) + " " + arg(2)
	case "udev-rules-service", "extra-special-file":
		return head + " " + arg(1)
	case "shepherd-service", "shepherd-timer":
		return head + " " + arg(1)
	}
	return ""
}

func sameMultiset(a, b map[string]int) bool {
	if len(a) != len(b) {
		return false
	}
	for key, count := range a {
		if b[key] != count {
			return false
		}
	}
	return true
}

// unifiedDiff prints one whole-file hunk. Line matching is an LCS; very large
// files fall back to a delete-all/add-all hunk instead of quadratic memory.
func unifiedDiff(name string, old, new []byte) string {
	a := splitLines(old)
	b := splitLines(new)
	var ops []string
	if len(a)*len(b) > 4_000_000 {
		for _, line := range a {
			ops = append(ops, "-"+line)
		}
		for _, line := range b {
			ops = append(ops, "+"+line)
		}
	} else {
		dp := make([][]int, len(a)+1)
		for i := range dp {
			dp[i] = make([]int, len(b)+1)
		}
		for i := len(a) - 1; i >= 0; i-- {
			for j := len(b) - 1; j >= 0; j-- {
				if a[i] == b[j] {
					dp[i][j] = dp[i+1][j+1] + 1
				} else if dp[i+1][j] >= dp[i][j+1] {
					dp[i][j] = dp[i+1][j]
				} else {
					dp[i][j] = dp[i][j+1]
				}
			}
		}
		i, j := 0, 0
		for i < len(a) && j < len(b) {
			switch {
			case a[i] == b[j]:
				ops = append(ops, " "+a[i])
				i++
				j++
			case dp[i+1][j] >= dp[i][j+1]:
				ops = append(ops, "-"+a[i])
				i++
			default:
				ops = append(ops, "+"+b[j])
				j++
			}
		}
		for ; i < len(a); i++ {
			ops = append(ops, "-"+a[i])
		}
		for ; j < len(b); j++ {
			ops = append(ops, "+"+b[j])
		}
	}
	var out strings.Builder
	fmt.Fprintf(&out, "--- a/%s\n+++ b/%s\n@@ -1,%d +1,%d @@\n", name, name, len(a), len(b))
	for _, op := range ops {
		out.WriteString(op)
		if !strings.HasSuffix(op, "\n") {
			out.WriteString("\n\\ No newline at end of file\n")
		}
	}
	return out.String()
}

func splitLines(data []byte) []string {
	text := string(data)
	if text == "" {
		return nil
	}
	lines := strings.SplitAfter(text, "\n")
	if lines[len(lines)-1] == "" {
		lines = lines[:len(lines)-1]
	}
	return lines
}
