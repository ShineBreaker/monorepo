// Command mergedefines folds fine-grained single-entry service defines of
// the real Guix-configs repository into one services collection per module
// file. It is a one-shot migration tool: it parses with the position-
// preserving reader, splices the raw bytes of absorbed items into
// the target collection, turns each
// absorbed define's documentation into the item comment above its first
// form, deletes the absorbed defines, and rewrites the assembly lines in
// config.scm/home.scm. Defines whose body is a computed block (let, map,
// append) are kept whole: they are logic, not packaging.
//
// Usage: mergedefines -repo DIR -spec FILE [-apply]
package main

import (
	"bytes"
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// fileSpec describes the merge inside one module file: the target
// collection define (existing, possibly renamed) and the defines absorbed
// into it, in config.scm assembly order.
type fileSpec struct {
	File       string   `json:"file"`       // repo-relative module file
	Target     string   `json:"target"`     // target define name after the merge
	RenameFrom string   `json:"renameFrom"` // existing define to rename, "" = create new
	Absorb     []string `json:"absorb"`     // defines folded in, in assembly order
}

// specsExample 是真实迁移用过的规格样本；-sample 打印它作为编写参考。
var specsExample = []fileSpec{
	{"lib/system/hardware.scm", "%system-hardware-services", "%system-udev-services",
		[]string{"%system-tuned-service", "%system-usb-autosuspend-udev", "%system-kernel-modules-services",
			"%system-kanata-service", "%system-bluetooth-service", "%system-earlyoom-service",
			"%system-fingerprint-udev", "%system-fprintd-service", "%system-opentabletdriver-service",
			"%system-rtkit-service", "%system-thermald-service"}},
	{"lib/system/services.scm", "%system-core-services", "",
		[]string{"%system-nix-ld-service", "%system-machine-id-service", "%system-xdg-dirs-service",
			"%system-mysql-service"}},
	{"lib/system/fs-services.scm", "%system-fs-services", "%system-fs-services",
		[]string{"%system-trash-utab-service", "%system-udisks-service"}},
	{"lib/system/networking.scm", "%system-networking-services", "%system-networking-services",
		[]string{"%system-dnsmasq-service", "%system-static-networking"}},
	{"lib/system/virtualization.scm", "%system-virtualization-services", "%system-virtualization-services",
		[]string{"%system-virtlog-service", "%system-waydroid-services"}},
	{"lib/system/desktop.scm", "%system-desktop-services", "",
		[]string{"%system-block-qq-hosts", "%system-fingerprint-pam", "%system-gamemode-service",
			"%system-gvfs-service", "%system-greetd-service", "%system-hibernate-polkit",
			"%system-sunshine-service"}},
	{"lib/system/users.scm", "%system-user-services", "",
		[]string{"%system-pam-limits", "%system-oo7-pam"}},
	{"lib/home/services.scm", "%home-tool-services", "%home-tool-services",
		[]string{"%home-neomacs-service", "%home-telemetry-service"}},
	{"lib/home/desktop.scm", "%home-desktop-services", "%home-desktop-services",
		[]string{"%home-essential-services"}},
	{"lib/home/environment.scm", "%home-file-extras", "%home-file-extras",
		[]string{"%home-environment-variables"}},
	{"lib/home/dotfiles.scm", "%home-dotfiles-services", "%home-dotfiles-services",
		[]string{"%home-dotfiles-links"}},
}

func main() {
	repo := flag.String("repo", "", "configuration repository root")
	specPath := flag.String("spec", "", "JSON file with the merge spec array")
	sample := flag.Bool("sample", false, "print a sample spec from a real migration and exit")
	apply := flag.Bool("apply", false, "write the files instead of printing a summary")
	flag.Parse()
	if *sample {
		out, _ := json.MarshalIndent(specsExample, "", "  ")
		fmt.Println(string(out))
		return
	}
	if *repo == "" || *specPath == "" {
		fmt.Fprintln(os.Stderr, "需要 -repo 与 -spec（-sample 打印规格样本）")
		os.Exit(2)
	}
	raw, err := os.ReadFile(*specPath)
	if err != nil {
		fmt.Fprintln(os.Stderr, "mergedefines:", err)
		os.Exit(1)
	}
	var specs []fileSpec
	if err := json.Unmarshal(raw, &specs); err != nil {
		fmt.Fprintln(os.Stderr, "mergedefines: 规格 JSON 解析失败:", err)
		os.Exit(1)
	}
	if err := run(*repo, specs, *apply); err != nil {
		fmt.Fprintln(os.Stderr, "mergedefines:", err)
		os.Exit(1)
	}
}

// edit is one byte-range replacement; edits are applied back-to-front.
type edit struct {
	start, end int
	text       []byte
}

func run(repo string, specs []fileSpec, apply bool) error {
	root, err := os.OpenRoot(repo)
	if err != nil {
		return err
	}
	defer root.Close()
	var changes []config.Change
	seen := map[string]bool{}
	plan := func(rel string, edit func([]byte) ([]byte, error)) error {
		if !filepath.IsLocal(rel) || filepath.Clean(rel) != rel || seen[rel] {
			return fmt.Errorf("文件路径无效或重复: %s", rel)
		}
		seen[rel] = true
		info, err := root.Lstat(rel)
		if err != nil {
			return err
		}
		if !info.Mode().IsRegular() {
			return fmt.Errorf("%s 不是普通文件", rel)
		}
		before, err := root.ReadFile(rel)
		if err != nil {
			return err
		}
		after, err := edit(before)
		if err != nil {
			return fmt.Errorf("%s: %w", rel, err)
		}
		if after != nil && !bytes.Equal(before, after) {
			changes = append(changes, config.Change{File: rel, Old: before, New: after})
		}
		return nil
	}
	for _, spec := range specs {
		if err := plan(spec.File, func(data []byte) ([]byte, error) { return mergeFile(data, spec) }); err != nil {
			return err
		}
	}
	for _, entry := range []string{"config.scm", "home.scm"} {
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
		if len(group) > 0 {
			if err := plan(entry, func(data []byte) ([]byte, error) { return mergeAssembly(data, group) }); err != nil {
				return err
			}
		}
	}
	label := "试运行将影响"
	if apply {
		if err := config.Write(&config.Repo{Root: repo}, changes, nil); err != nil {
			return err
		}
		label = "已改写"
	}
	fmt.Printf("%s %d 个文件\n", label, len(changes))
	for _, change := range changes {
		fmt.Println("  " + change.File)
	}
	return nil
}

// topDefine finds the top-level (define NAME …) form.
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

// docBlock returns the contiguous ;; lines directly above node (the
// define's documentation) with their byte span including line-leading
// whitespace, mirroring the item-comment rule.
func docBlock(data []byte, root, node *sexp.Node) (lines []string, start, end int) {
	// 找 node 在 root 直接子级里的前一个兄弟序列。
	idx := -1
	for i, child := range root.Children {
		if child == node {
			idx = i
			break
		}
	}
	if idx < 0 {
		return nil, 0, 0
	}
	type piece struct {
		text  string
		start int
		end   int
	}
	var pieces []piece
	for i := idx - 1; i >= 0; i-- {
		child := root.Children[i]
		switch child.Kind {
		case sexp.Whitespace:
			if strings.Count(child.Text, "\n") > 1 {
				i = -1
			}
		case sexp.Comment:
			if !strings.HasPrefix(child.Text, ";;") || strings.HasPrefix(child.Text, ";;;") || len(bytes.TrimSpace(data[lineStart(data, child.Start):child.Start])) != 0 {
				i = -1
				break
			}
			t := strings.TrimPrefix(child.Text, ";;")
			t = strings.TrimPrefix(t, " ")
			pieces = append([]piece{{t, child.Start, child.End}}, pieces...)
		default:
			i = -1
		}
	}
	if len(pieces) == 0 {
		return nil, 0, 0
	}
	for _, p := range pieces {
		lines = append(lines, p.text)
	}
	start = pieces[0].start
	// 回退到行首
	for start > 0 && data[start-1] != '\n' && (data[start-1] == ' ' || data[start-1] == '\t') {
		start--
	}
	end = pieces[len(pieces)-1].end
	return lines, start, end
}

// bodyList returns the (list …) node that forms the define's value, or
// nil when the body is a computed block.
func bodyList(def *sexp.Node) *sexp.Node {
	forms := def.Forms()
	if len(forms) == 3 && forms[2].IsList("list") && forms[2].Prefix == "" {
		return forms[2]
	}
	return nil
}

// insertionPoint locates where absorbed items join the target define's
// body. Plain (list …) bodies and let/let* bodies ending in a list insert
// into that list. An append whose last argument is itself a list extends
// it; otherwise the items go into a fresh (list …) appended as the final
// argument (wrap=true), which preserves the original assembly order
// exactly. Anything else fails closed.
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
	var edits []edit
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
		doc, dstart, _ := docBlock(data, src.Root, def)
		if len(lst.Forms()) < 2 {
			return nil, fmt.Errorf("%s 的 list 为空", name)
		}
		for _, line := range doc {
			items.WriteString("\n    ;;")
			if line != "" {
				items.WriteString(" " + line)
			}
		}
		items.WriteString("\n    ")
		items.WriteString(listBody(data, lst))
		start, end := lineRange(data, def)
		if len(doc) > 0 {
			start = dstart
		}
		edits = append(edits, edit{start, end, nil})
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
		// 重命名。
		if spec.RenameFrom != spec.Target {
			nameNode := targetDef.Forms()[1]
			edits = append(edits, edit{nameNode.Start, nameNode.End, []byte(spec.Target)})
		}
		// 在插入点闭括号前写入各 chunk；wrap 时新起一个 (list …) 包裹，
		// 挂在 append 末尾，保持原装配顺序。
		text := items.String()
		if wrap && text != "" {
			text = "\n   (list" + text + ")"
		}
		edits = append(edits, edit{lst.Close, lst.Close, []byte(text)})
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

// Retain each form verbatim. Layout between items may change, but a newline
// in a string, here-document or block comment belongs to the item's source.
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

func applyEdits(data []byte, edits []edit) ([]byte, error) {
	sort.Slice(edits, func(i, j int) bool { return edits[i].start < edits[j].start })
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

// Only adjacent append arguments can be folded together without moving
// unrelated services. Ignore quoted data and require a unique occurrence.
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
	var edits []edit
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
					edits = append(edits, edit{ref.node.Start, ref.node.End, []byte(spec.Target)})
				}
				continue
			}
			if ref.parent != first.parent || ref.index != first.index+i {
				return nil, fmt.Errorf("装配项 %s 未按规格相邻排列", name)
			}
			start, end := lineRange(data, ref.node)
			edits = append(edits, edit{start, end, nil})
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
