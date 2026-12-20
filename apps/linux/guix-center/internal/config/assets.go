// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"fmt"
	"os"
	"path"
	"path/filepath"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// assetHopLimit 是沿符号找资产表达式的最大跳数：define 指向 define 指向
// (local-file …) 的两跳覆盖了常见的中转写法。
const assetHopLimit = 2

// repoFileHead 是迁移规范 G6 的仓库根相对文件表单；它解析成 AssetLocalFile，
// 区别只在基准目录是仓库根而不是源文件所在目录。
const repoFileHead = "%repo-file"

// inlineFileKinds 把内嵌文件表单头映射到资产类型。
var inlineFileKinds = map[string]AssetKind{
	"plain-file":    AssetPlainFile,
	"program-file":  AssetProgramFile,
	"computed-file": AssetComputedFile,
}

// assetKey 是资产引用的去重键：同一表单在同一文件里重复出现只记一次。
type assetKey struct {
	kind   AssetKind
	file   string
	start  int
	target string
}

// assetScan 是一次资产收集的遍历状态。
type assetScan struct {
	m     *Model
	seen  map[string]bool         // 已跟进的符号，防环
	dedup map[assetKey]bool       // 已收录的资产
	srcs  map[string]*sexp.Source // 只为行号解析，按文件缓存
	out   []AssetRef
}

func (m *Model) extractAssets(file string, n *sexp.Node) []AssetRef {
	if m == nil || n == nil {
		return nil
	}
	v := &assetScan{
		m:     m,
		seen:  make(map[string]bool),
		dedup: make(map[assetKey]bool),
		srcs:  make(map[string]*sexp.Source),
	}
	v.walk(file, n, 0)
	return v.out
}

// walk 深度优先遍历 n：每遇到资产表单记录一条，继续深入正文（gexp、list、
// quasiquote 的子树都在 Children 里），遇到符号就沿绑定与仓库 define 跟进。
func (v *assetScan) walk(file string, n *sexp.Node, hops int) {
	if n == nil {
		return
	}
	if n.Kind == sexp.Symbol {
		v.follow(file, n, hops)
		return
	}
	if n.Kind == sexp.List && n.Prefix == "" {
		switch n.Head() {
		case "local-file":
			v.addLocalFile(file, n, false)
			return // 路径参数不是资产容器
		case repoFileHead:
			v.addLocalFile(file, n, true)
			return
		case "plain-file":
			v.addInlineFile(file, n, AssetPlainFile)
		case "program-file":
			v.addInlineFile(file, n, AssetProgramFile)
		case "computed-file":
			v.addInlineFile(file, n, AssetComputedFile)
		}
	}
	for _, child := range n.Children {
		v.walk(file, child, hops)
	}
}

// add 收录一条资产引用，按 (Kind, SourceFile, Node.Start, TargetPath) 去重。
func (v *assetScan) add(ref AssetRef) {
	key := assetKey{kind: ref.Kind, file: ref.SourceFile, start: ref.Node.Start, target: ref.TargetPath}
	if v.dedup[key] {
		return
	}
	v.dedup[key] = true
	v.out = append(v.out, ref)
}

// addLocalFile 记录 (local-file …) 或 (%repo-file …)。路径能静态折叠时按
// 基准目录拼合成仓库相对路径并探测目标；折叠不出或越出仓库根时留原文，
// Resolved 保持 false，界面据此只显示引用而不提供打开动作。
func (v *assetScan) addLocalFile(file string, n *sexp.Node, fromRoot bool) {
	ref := AssetRef{Kind: AssetLocalFile, SourceFile: file, Node: n, Line: v.line(file, n.Start)}
	forms := n.Forms()
	if len(forms) < 2 {
		ref.Name = v.text(file, n)
		v.add(ref)
		return
	}
	arg := forms[1]
	raw, ok := v.foldText(file, arg, 0, make(map[string]bool))
	if !ok {
		ref.Name = v.text(file, arg)
		v.add(ref)
		return
	}
	base := "."
	if !fromRoot {
		base = filepath.Dir(repoRelative(v.m.Repo, file))
	}
	rel, inside := assetRelPath(v.m.Repo, base, raw)
	if !inside {
		ref.Name = v.text(file, arg)
		v.add(ref)
		return
	}
	ref.TargetPath = rel
	ref.Name = path.Base(rel)
	ref.Exists, ref.IsDir, ref.Executable = statAsset(v.m.Repo, rel)
	ref.Resolved = true
	v.add(ref)
}

// addInlineFile 记录内嵌文件表单：(plain-file NAME CONTENT) 的字面正文记进
// InlineText 与 ContentNode，(program-file …)/(computed-file …) 带上表单节点，
// 正文里的资产引用由调用方继续向下遍历。
func (v *assetScan) addInlineFile(file string, n *sexp.Node, kind AssetKind) {
	ref := AssetRef{
		Kind:       kind,
		SourceFile: file,
		Node:       n,
		Line:       v.line(file, n.Start),
		Executable: kind == AssetProgramFile,
	}
	forms := n.Forms()
	if len(forms) > 1 {
		ref.Name = valueText(forms[1], v.data(file))
	}
	switch kind {
	case AssetPlainFile:
		if len(forms) > 2 && forms[2].Kind == sexp.String {
			if text, ok := forms[2].Value(); ok {
				ref.InlineText = text
				ref.ContentNode = forms[2]
				ref.Resolved = true
			}
		}
	default:
		// 内嵌表单本身就是文件，正文能否计算不影响它可被编辑。
		ref.Resolved = true
	}
	v.add(ref)
}

// follow 沿引用点找资产表达式：先看同文件外层 let/let* 等局部绑定，再看仓库
// 顶层 define，最多 assetHopLimit 跳。只有目标值本身像资产容器（资产表单、
// 符号或 list/append 一类数据构造）才展开，包和记录 define 不跟进。
func (v *assetScan) follow(file string, sym *sexp.Node, hops int) {
	if hops >= assetHopLimit || sym.Text == "" {
		return
	}
	key := file + "\x00" + sym.Text
	if v.seen[key] {
		return
	}
	value, origin, ok := v.binding(file, sym.Text, sym.Start)
	if !ok || !assetCandidate(value) {
		return
	}
	v.seen[key] = true
	v.walk(origin, value, hops+1)
}

// binding 是符号在 offset 处的求值目标：局部绑定优先，其次是仓库 define。
// 返回的 file 是目标值所在文件，跨文件引用的 local-file 按它的目录解析。
func (v *assetScan) binding(file, name string, offset int) (*sexp.Node, string, bool) {
	if src := v.source(file); src != nil {
		if value, ok := localBinding(src.Root, name, offset); ok {
			return value, file, true
		}
	}
	site, ok := v.m.resolveSite(file, name)
	if !ok {
		return nil, "", false
	}
	return site.value, site.file, true
}

// assetCandidate 判断一个符号的值是否值得展开成资产：资产表单、另一个符号，
// 或者 list/append 一类数据构造。上游包定义与记录构造器由此不进入遍历。
func assetCandidate(n *sexp.Node) bool {
	for n != nil && n.Kind == sexp.Quote && len(n.Children) == 1 {
		n = n.Children[0]
	}
	if n == nil {
		return false
	}
	switch n.Kind {
	case sexp.Symbol:
		return true
	case sexp.List:
		head := n.Head()
		if _, ok := inlineFileKinds[head]; ok {
			return true
		}
		return head == "local-file" || head == repoFileHead || constructorHeads[head]
	}
	return false
}

// foldText 静态折叠出资产路径的文本：字面字符串、string-append、机器档案里
// 的字符串标量、仓库 define 与局部绑定的字符串值。
func (v *assetScan) foldText(file string, n *sexp.Node, hops int, seen map[string]bool) (string, bool) {
	if n == nil {
		return "", false
	}
	switch n.Kind {
	case sexp.String:
		return n.Value()
	case sexp.Quote:
		if len(n.Children) == 1 {
			return v.foldText(file, n.Children[0], hops, seen)
		}
	case sexp.Symbol:
		if hops >= assetHopLimit {
			return "", false
		}
		key := file + "\x00" + n.Text
		if seen[key] {
			return "", false
		}
		value, origin, ok := v.binding(file, n.Text, n.Start)
		if !ok {
			return "", false
		}
		seen[key] = true
		return v.foldText(origin, value, hops+1, seen)
	case sexp.List:
		if n.Prefix != "" {
			return "", false
		}
		forms := n.Forms()
		switch n.Head() {
		case "string-append":
			var b strings.Builder
			for _, arg := range forms[1:] {
				part, ok := v.foldText(file, arg, hops, seen)
				if !ok {
					return "", false
				}
				b.WriteString(part)
			}
			return b.String(), true
		case "assume-source-relative-file-name":
			if len(forms) == 2 {
				return v.foldText(file, forms[1], hops, seen)
			}
		case "current-filename":
			if len(forms) == 1 && v.m.Repo != nil {
				return v.m.Repo.Abs(repoRelative(v.m.Repo, file)), true
			}
		case "dirname":
			if len(forms) == 2 {
				part, ok := v.foldText(file, forms[1], hops, seen)
				if !ok {
					return "", false
				}
				return filepath.Dir(part), true
			}
		case "machine-ref", "machine-required":
			if text, ok := v.m.machineScalar(file, n); ok {
				return text, true
			}
		}
	}
	return "", false
}

// machineScalar 读 (machine-ref 'key) / (machine-required 'key) 的字符串标量：
// 档案里有该键就用档案值，否则用 machine-ref 的字符串默认值。
func (m *Model) machineScalar(file string, n *sexp.Node) (string, bool) {
	key, _, def, ok := machineRefOf(n, m.fileData(file))
	if !ok {
		return "", false
	}
	if arch := m.machineArchive(); arch != nil {
		if i, found := machinePairIndex(arch, key); found {
			value := arch.Pairs[i].Value
			if value.Node != nil && value.Node.Kind == sexp.String {
				return value.Value, true
			}
		}
	}
	if def != "" {
		return def, true
	}
	return "", false
}

// localBinding 找 offset 处可见的 let/let* /letrec 绑定 NAME 的值，最内层
// 的绑定胜出。绑定对的 () 与 [] 写法在读取器里是同一个 List 节点。
func localBinding(root *sexp.Node, name string, offset int) (*sexp.Node, bool) {
	var found *sexp.Node
	var walk func(*sexp.Node)
	walk = func(n *sexp.Node) {
		if n == nil || n.Start > offset || n.End < offset {
			return
		}
		if n.Kind == sexp.List && n.Prefix == "" {
			switch n.Head() {
			case "let", "let*", "letrec", "letrec*":
				if value, ok := letBinding(n, name); ok {
					found = value
				}
			}
		}
		for _, child := range n.Children {
			walk(child)
		}
	}
	walk(root)
	return found, found != nil
}

// letBinding 读 (let NAME BINDINGS BODY …) 里 NAME 的绑定值，取值第一个
// 形如 (NAME EXPR) 的绑定对。
func letBinding(let *sexp.Node, name string) (*sexp.Node, bool) {
	forms := let.Forms()
	if len(forms) < 2 {
		return nil, false
	}
	bindings := forms[1]
	if bindings.Kind == sexp.Symbol {
		// 命名 let：(let loop ((i 0)) …)
		if len(forms) < 3 {
			return nil, false
		}
		bindings = forms[2]
	}
	if bindings.Kind != sexp.List {
		return nil, false
	}
	for _, pair := range bindings.Forms() {
		parts := pair.Forms()
		if len(parts) >= 2 && parts[0].Kind == sexp.Symbol && parts[0].Text == name {
			return parts[1], true
		}
	}
	return nil, false
}

// assetRelPath 把资产路径拼到 base 目录并确认结果仍在仓库根内。
func assetRelPath(repo *Repo, base, raw string) (string, bool) {
	raw = strings.TrimSpace(raw)
	if raw == "" {
		return "", false
	}
	var rel string
	if filepath.IsAbs(raw) {
		if repo == nil {
			return "", false
		}
		r, err := filepath.Rel(repo.Root, filepath.Clean(raw))
		if err != nil {
			return "", false
		}
		rel = r
	} else {
		rel = filepath.Join(base, raw)
	}
	rel = filepath.ToSlash(filepath.Clean(rel))
	if rel == ".." || strings.HasPrefix(rel, "../") || path.IsAbs(rel) {
		return "", false
	}
	return rel, true
}

// repoRelative 把文件路径换成仓库相对路径，已相对的原样返回。
func repoRelative(repo *Repo, file string) string {
	file = filepath.FromSlash(file)
	if !filepath.IsAbs(file) {
		return file
	}
	if repo == nil {
		return file
	}
	rel, err := filepath.Rel(repo.Root, filepath.Clean(file))
	if err != nil {
		return file
	}
	return rel
}

// statAsset 探测仓库相对路径的存在性、目录标记与执行位。
func statAsset(repo *Repo, rel string) (exists, isDir, exec bool) {
	if repo == nil || rel == "" {
		return false, false, false
	}
	root, err := os.OpenRoot(repo.Root)
	if err != nil {
		return false, false, false
	}
	defer root.Close()
	info, err := root.Stat(rel)
	if err != nil {
		return false, false, false
	}
	return true, info.IsDir(), info.Mode().Perm()&0o111 != 0
}

// source 给出行号解析用的源码：模型已加载的文件直接用，未加载的按需读盘解析。
func (v *assetScan) source(file string) *sexp.Source {
	if src, ok := v.srcs[file]; ok {
		return src
	}
	var src *sexp.Source
	if f := v.m.Files[file]; f != nil {
		src = f.Src
	} else if data := v.m.fileData(file); data != nil {
		src, _ = sexp.Parse(data)
	} else if v.m.Repo != nil {
		if data, err := os.ReadFile(v.m.Repo.Abs(file)); err == nil {
			src, _ = sexp.Parse(data)
		}
	}
	v.srcs[file] = src
	return src
}

// line 返回 offset 的 1 基行号，源码读不到时是 0。
func (v *assetScan) line(file string, offset int) int {
	src := v.source(file)
	if src == nil {
		return 0
	}
	line, _ := src.LineCol(offset)
	return line
}

// data 是文件源码，用于取值文本。
func (v *assetScan) data(file string) []byte {
	if src := v.source(file); src != nil {
		return src.Data
	}
	return v.m.fileData(file)
}

// text 是节点的源码原文，折叠不出路径时给界面展示用。
func (v *assetScan) text(file string, n *sexp.Node) string {
	if n == nil {
		return ""
	}
	data := v.data(file)
	if n.Start >= 0 && n.End <= len(data) && n.Start <= n.End {
		if text := strings.TrimSpace(string(data[n.Start:n.End])); text != "" {
			return text
		}
	}
	return n.Text
}

// serviceAssets 是服务条目 index 所引用的资产，经 ServiceOwner 定位条目
// 本身与它所在的文件。
func (m *Model) serviceAssets(collID string, index int) []AssetRef {
	c, owner, err := m.ServiceOwner(collID, index)
	if err != nil {
		return nil
	}
	file := c.File
	if owner < len(c.ServiceFiles) && c.ServiceFiles[owner] != "" {
		file = c.ServiceFiles[owner]
	}
	return m.extractAssets(file, c.Services[owner])
}

// setPlainFileContent 替换 (plain-file NAME CONTENT) 的字面正文。区间必须
// 正好是某个已加载文件里 plain-file 的字符串字面量节点，否则 fail-closed。
func (m *Model) setPlainFileContent(file string, nodeStart, nodeEnd int, content string) ([]Change, error) {
	if m == nil {
		return nil, errs.ErrNotFound
	}
	f := m.Files[file]
	if f == nil || f.Src == nil {
		return nil, fmt.Errorf("%s: %w", file, errs.ErrNotFound)
	}
	form, ok := plainFileAt(f.Src.Root, nodeStart, nodeEnd)
	if !ok {
		return nil, fmt.Errorf("%s 的 [%d:%d] 不是 plain-file 的字面正文: %w", file, nodeStart, nodeEnd, errs.ErrUnsupportedShape)
	}
	literal := sexp.QuoteString(content)
	parsed, err := sexp.Parse([]byte(literal))
	if err != nil {
		return nil, fmt.Errorf("内嵌正文无法编码成 Scheme 字符串: %w: %v", errs.ErrValidation, err)
	}
	forms := parsed.Root.Forms()
	if len(forms) != 1 {
		return nil, fmt.Errorf("内嵌正文编码结果不是单个字符串: %w", errs.ErrValidation)
	}
	if value, ok := forms[0].Value(); !ok || value != content {
		return nil, fmt.Errorf("内嵌正文编码回读与写入值不一致: %w", errs.ErrValidation)
	}
	summary := "编辑内嵌文件"
	if name := strings.TrimSpace(valueText(form.Forms()[1], f.Data)); name != "" {
		summary += " " + name
	}
	change, err := m.change(file, sexp.Replace(f.Data, nodeStart, nodeEnd, []byte(literal)), summary, "")
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// plainFileAt 找覆盖 [start:end] 的那条 plain-file 表单的字面正文节点。
func plainFileAt(root *sexp.Node, start, end int) (*sexp.Node, bool) {
	var found *sexp.Node
	var walk func(*sexp.Node)
	walk = func(n *sexp.Node) {
		if n == nil || found != nil || n.Start > start || n.End < end {
			return
		}
		if n.Kind == sexp.List && n.Prefix == "" && n.Head() == "plain-file" {
			forms := n.Forms()
			if len(forms) > 2 {
				content := forms[2]
				if content.Kind == sexp.String && content.Start == start && content.End == end {
					found = n
					return
				}
			}
		}
		for _, child := range n.Children {
			walk(child)
		}
	}
	walk(root)
	return found, found != nil
}

// missingAssets 是全部已加载文件里静态解析成功、但仓库内不存在的本地文件
// 引用，按来源文件、行与目标去重。
func (m *Model) missingAssets() []AssetRef {
	if m == nil {
		return nil
	}
	type missingKey struct {
		file, target string
		line         int
	}
	seen := make(map[missingKey]bool)
	var out []AssetRef
	for _, rel := range m.LoadOrder {
		f := m.Files[rel]
		if f == nil || f.Src == nil {
			continue
		}
		for _, ref := range m.extractAssets(rel, f.Src.Root) {
			if ref.Kind != AssetLocalFile || !ref.Resolved || ref.Exists {
				continue
			}
			key := missingKey{file: ref.SourceFile, target: ref.TargetPath, line: ref.Line}
			if seen[key] {
				continue
			}
			seen[key] = true
			out = append(out, ref)
		}
	}
	return out
}

// assetIssues 把缺失的资产引用转成可显示的 issue。
func (m *Model) assetIssues() []Issue {
	missing := m.missingAssets()
	if len(missing) == 0 {
		return nil
	}
	issues := make([]Issue, 0, len(missing))
	for _, a := range missing {
		issues = append(issues, Issue{
			File:    a.SourceFile,
			Line:    a.Line,
			Message: fmt.Sprintf("目标文件缺失: %s", a.TargetPath),
		})
	}
	return issues
}
