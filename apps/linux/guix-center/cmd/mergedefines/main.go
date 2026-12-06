// Command mergedefines folds fine-grained single-entry service defines of
// the real Guix-configs repository into one services collection per module
// file. It is a one-shot migration tool: it parses with the position-
// preserving reader, splices the raw bytes of absorbed list bodies into
// the target collection (re-indented by the column delta), turns each
// absorbed define's documentation into the item comment above its first
// form, deletes the absorbed defines, and rewrites the assembly lines in
// config.scm/home.scm. Defines whose body is a computed block (let, map,
// append) are kept whole: they are logic, not packaging.
//
// Usage: mergedefines -repo DIR [-apply]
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
	var written []string
	for _, spec := range specs {
		out, err := mergeFile(repo, spec)
		if err != nil {
			return fmt.Errorf("%s: %w", spec.File, err)
		}
		if out != nil {
			path := filepath.Join(repo, spec.File)
			if apply {
				if err := os.WriteFile(path, out, 0o644); err != nil {
					return err
				}
			}
			written = append(written, spec.File)
		}
	}
	for _, entry := range []string{"config.scm", "home.scm"} {
		out, err := mergeAssembly(repo, entry, specs)
		if err != nil {
			return fmt.Errorf("%s: %w", entry, err)
		}
		if out != nil {
			if apply {
				if err := os.WriteFile(filepath.Join(repo, entry), out, 0o644); err != nil {
					return err
				}
			}
			written = append(written, entry)
		}
	}
	fmt.Printf("%s %d 个文件\n", map[bool]string{true: "已改写", false: "试运行将影响"}[apply], len(written))
	for _, f := range written {
		fmt.Println("  " + f)
	}
	return nil
}

// parseFile reads and parses one repo file.
func parseFile(repo, rel string) ([]byte, *sexp.Source, error) {
	data, err := os.ReadFile(filepath.Join(repo, rel))
	if err != nil {
		return nil, nil, err
	}
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, nil, err
	}
	return data, src, nil
}

// topDefine finds the top-level (define NAME …) form.
func topDefine(root *sexp.Node, name string) *sexp.Node {
	for _, child := range root.Children {
		if child.Kind != sexp.List {
			continue
		}
		vals := dataChildren(child)
		if len(vals) >= 2 && vals[0].Kind == sexp.Symbol && vals[0].Text == "define" &&
			vals[1].Kind == sexp.Symbol && vals[1].Text == name {
			return child
		}
	}
	return nil
}

// dataChildren is the node's children without whitespace and comments.
func dataChildren(node *sexp.Node) []*sexp.Node {
	var out []*sexp.Node
	for _, c := range node.Children {
		if c.Kind != sexp.Whitespace && c.Kind != sexp.Comment {
			out = append(out, c)
		}
	}
	return out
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
			if !strings.HasPrefix(child.Text, ";;") {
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
	// children: define NAME value ; skip whitespace
	var vals []*sexp.Node
	for _, c := range def.Children {
		if c.Kind == sexp.Whitespace || c.Kind == sexp.Comment {
			continue
		}
		vals = append(vals, c)
	}
	if len(vals) < 3 {
		return nil
	}
	body := vals[2]
	if body.Kind == sexp.List && len(body.Children) > 0 {
		for _, c := range body.Children {
			if c.Kind == sexp.Symbol && c.Text == "list" {
				return body
			}
			if c.Kind != sexp.Whitespace && c.Kind != sexp.Comment {
				return nil
			}
		}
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
	vals := dataChildren(def)
	if len(vals) < 3 {
		return nil, false
	}
	cur := vals[2]
	for depth := 0; depth < 8; depth++ {
		if cur.Kind != sexp.List {
			return nil, false
		}
		inner := dataChildren(cur)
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
			if last.Kind == sexp.List {
				linner := dataChildren(last)
				if len(linner) > 0 && linner[0].Kind == sexp.Symbol && linner[0].Text == "list" {
					return last, false
				}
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

func columnOf(data []byte, pos int) int {
	return pos - lineStart(data, pos)
}

// indent returns the whitespace at the start of pos's line.
func indentAt(data []byte, pos int) string {
	ls := lineStart(data, pos)
	i := ls
	for i < len(data) && (data[i] == ' ' || data[i] == '\t') {
		i++
	}
	return string(data[ls:i])
}

// mergeFile performs the merge inside one module file and returns the new
// bytes, or nil when nothing changed.
func mergeFile(repo string, spec fileSpec) ([]byte, error) {
	data, src, err := parseFile(repo, spec.File)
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
	// 新集合：插入到第一个被吸收 define 的注释块之前。
	var createAt int
	var createIndent string

	// 收集每个被吸收 define 的内容文本。
	type chunk struct {
		name string
		doc  []string
		body string // 重新缩进后的条目文本（含条目间 trivia）
	}
	var chunks []chunk
	for _, name := range spec.Absorb {
		def := topDefine(src.Root, name)
		if def == nil {
			return nil, fmt.Errorf("被吸收 define %s 不存在", name)
		}
		lst := bodyList(def)
		if lst == nil {
			return nil, fmt.Errorf("%s 的体不是字面 (list …)，失败关闭", name)
		}
		doc, dstart, dend := docBlock(data, src.Root, def)
		// 提取 list 内层文本：第一个数据节点到 list 闭括号前。
		var first *sexp.Node
		for _, c := range lst.Children {
			if c.Kind != sexp.Whitespace && c.Kind != sexp.Comment && !(c.Kind == sexp.Symbol && c.Text == "list") {
				first = c
				break
			}
		}
		if first == nil {
			return nil, fmt.Errorf("%s 的 list 为空，失败关闭", name)
		}
		innerStart := first.Start
		// 内层文本含条目间注释：第一数据节点到闭括号前。
		closePos := lst.End - 1
		inner := string(data[innerStart:closePos])
		inner = strings.TrimRight(inner, " \t\n")
		// 重新缩进：delta = 目标列(4) − 第一数据节点原列。后续行按 delta 平移。
		srcCol := columnOf(data, innerStart)
		delta := 4 - srcCol
		lines := strings.Split(inner, "\n")
		for i := 1; i < len(lines); i++ {
			lines[i] = shiftLine(lines[i], delta)
		}
		chunks = append(chunks, chunk{name, doc, strings.Join(lines, "\n")})

		// 删除整个 define 及其注释块：从注释行首（或 define 行首）吃到
		// define 闭括号后最近的换行（含）。
		start := def.Start
		if len(doc) > 0 && dstart < start {
			start = dstart
			_ = dend
		} else {
			start = lineStart(data, def.Start)
		}
		end := def.End
		// 吃到行尾换行。
		for end < len(data) && data[end] != '\n' {
			end++
		}
		if end < len(data) {
			end++ // 含换行
		}
		edits = append(edits, edit{start, end, nil})
		if createAt == 0 || start < createAt {
			createAt = start
			createIndent = ""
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
			nameNode := dataChildren(targetDef)[1]
			edits = append(edits, edit{nameNode.Start, nameNode.End, []byte(spec.Target)})
		}
		// 在插入点闭括号前写入各 chunk；wrap 时新起一个 (list …) 包裹，
		// 挂在 append 末尾，保持原装配顺序。
		insertPos := lst.End - 1
		var text strings.Builder
		if wrap {
			text.WriteString("\n   (list")
		}
		for _, ch := range chunks {
			text.WriteString("\n")
			for _, line := range ch.doc {
				if line == "" {
					text.WriteString("    ;;\n")
				} else {
					text.WriteString("    ;; " + line + "\n")
				}
			}
			text.WriteString("    " + ch.body)
		}
		if wrap {
			text.WriteString(")")
		}
		edits = append(edits, edit{insertPos, insertPos, []byte(text.String())})
	} else {
		// 创建新集合：位置在第一个被吸收 define 原址。
		var text strings.Builder
		text.WriteString("(define " + spec.Target + "\n  (list")
		for i, ch := range chunks {
			text.WriteString("\n")
			for _, line := range ch.doc {
				if line == "" {
					text.WriteString("    ;;\n")
				} else {
					text.WriteString("    ;; " + line + "\n")
				}
			}
			text.WriteString("    " + ch.body)
			if i == len(chunks)-1 {
				text.WriteString("))")
			}
		}
		text.WriteString("\n")
		edits = append(edits, edit{createAt, createAt, []byte(text.String())})
		_ = createIndent
	}

	out := applyEdits(data, edits)
	// 验证：重新解析必须成功，被吸收符号不再出现，目标符号出现。
	if _, err := sexp.Parse(out); err != nil {
		return nil, fmt.Errorf("合并后解析失败: %w", err)
	}
	for _, name := range spec.Absorb {
		if bytes.Contains(out, []byte("(define "+name)) {
			return nil, fmt.Errorf("合并后 %s 的定义仍在", name)
		}
	}
	if !bytes.Contains(out, []byte("(define "+spec.Target)) {
		return nil, fmt.Errorf("合并后目标集合 %s 不存在", spec.Target)
	}
	return out, nil
}

// shiftLine moves a continuation line by delta columns: positive adds
// spaces, negative strips up to -delta leading spaces.
func shiftLine(line string, delta int) string {
	if delta > 0 {
		return strings.Repeat(" ", delta) + line
	}
	strip := -delta
	i := 0
	for i < len(line) && i < strip && line[i] == ' ' {
		i++
	}
	return line[i:]
}

func applyEdits(data []byte, edits []edit) []byte {
	sort.Slice(edits, func(i, j int) bool { return edits[i].start > edits[j].start })
	out := bytes.Clone(data)
	for _, e := range edits {
		out = append(out[:e.start], append(bytes.Clone(e.text), out[e.end:]...)...)
	}
	return out
}

// mergeAssembly rewrites config.scm / home.scm: absorbed symbols leave the
// append list. When the merge renamed an existing collection the renamed
// line already carries the target name, so absorbed lines are just deleted;
// when the target is a new define the file's first absorbed symbol's line
// becomes the target line.
func mergeAssembly(repo, entry string, specs []fileSpec) ([]byte, error) {
	data, err := os.ReadFile(filepath.Join(repo, entry))
	if err != nil {
		return nil, err
	}
	type op struct {
		symbol  string
		replace string // "" = 删除整行
	}
	var ops []op
	wantPrefix := "lib/system/"
	if entry == "home.scm" {
		wantPrefix = "lib/home/"
	}
	for _, spec := range specs {
		if !strings.HasPrefix(spec.File, wantPrefix) {
			continue
		}
		if spec.RenameFrom != "" {
			if spec.RenameFrom != spec.Target {
				ops = append(ops, op{spec.RenameFrom, spec.Target})
			}
			for _, name := range spec.Absorb {
				ops = append(ops, op{name, ""})
			}
		} else {
			for i, name := range spec.Absorb {
				if i == 0 {
					ops = append(ops, op{name, spec.Target})
				} else {
					ops = append(ops, op{name, ""})
				}
			}
		}
	}
	lines := strings.Split(string(data), "\n")
	for _, o := range ops {
		done := false
		for i, ln := range lines {
			if strings.TrimSpace(ln) != o.symbol {
				continue
			}
			if o.replace == "" {
				lines = append(lines[:i], lines[i+1:]...)
			} else {
				indent := ln[:len(ln)-len(strings.TrimLeft(ln, " \t"))]
				lines[i] = indent + o.replace
			}
			done = true
			break
		}
		if !done {
			return nil, fmt.Errorf("装配行里找不到符号 %s", o.symbol)
		}
	}
	out := []byte(strings.Join(lines, "\n"))
	if bytes.Equal(out, data) {
		return nil, nil
	}
	if _, err := sexp.Parse(out); err != nil {
		return nil, fmt.Errorf("改写后解析失败: %w", err)
	}
	return out, nil
}
