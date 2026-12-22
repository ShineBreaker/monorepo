// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"crypto/sha256"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"syscall"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

func isFile(path string) bool {
	info, err := os.Stat(path)
	return err == nil && info.Mode().IsRegular()
}

func isDir(path string) bool {
	info, err := os.Stat(path)
	return err == nil && info.IsDir()
}

func readFile(root *os.Root, rel string) (*File, error) {
	// A FIFO in a configuration path must not block opening the model.
	f, err := root.OpenFile(rel, os.O_RDONLY|syscall.O_NONBLOCK, 0)
	if err != nil {
		if os.IsNotExist(err) {
			return nil, fmt.Errorf("%s: %w", rel, errs.ErrNotFound)
		}
		return nil, err
	}
	defer f.Close()
	info, err := f.Stat()
	if err != nil {
		return nil, err
	}
	if !info.Mode().IsRegular() {
		return nil, fmt.Errorf("%s 不是普通文件: %w", rel, errs.ErrUnsupportedShape)
	}
	data, err := io.ReadAll(f)
	if err != nil {
		return nil, err
	}
	src, err := sexp.Parse(data)
	if err != nil {
		return nil, err
	}
	return &File{
		Path:    rel,
		Data:    data,
		SHA256:  sha256.Sum256(data),
		Size:    info.Size(),
		ModTime: info.ModTime(),
		Src:     src,
	}, nil
}

func relativePath(root, path string) (string, error) {
	rel, err := filepath.Rel(root, path)
	if err != nil {
		return "", err
	}
	rel = filepath.ToSlash(rel)
	if rel == ".." || strings.HasPrefix(rel, "../") {
		return "", fmt.Errorf("%s 在仓库之外: %w", path, errs.ErrValidation)
	}
	return rel, nil
}

func readFileCached(root *os.Root, rel string, prev, preloaded map[string]*File) (*File, error) {
	if preloaded != nil {
		if f := preloaded[rel]; f != nil {
			return f, nil
		}
	}
	if prev != nil {
		if pf := prev[rel]; pf != nil && pf.Src != nil && pf.Size >= 0 && !pf.ModTime.IsZero() {
			if info, err := root.Lstat(rel); err == nil && info.Mode().IsRegular() && info.Size() == pf.Size && info.ModTime().Equal(pf.ModTime) {
				return pf, nil
			}
		}
	}
	return readFile(root, rel)
}

func fileBase(rel string) string {
	base := filepath.Base(rel)
	return strings.TrimSuffix(base, filepath.Ext(base))
}

func pathParts(rel string) []string {
	if rel == "" || rel == "." {
		return nil
	}
	return strings.Split(filepath.ToSlash(rel), "/")
}

// unwrapList returns the list behind a quote, or the node itself when it
// is already a list.
func unwrapList(n *sexp.Node) *sexp.Node {
	if n == nil {
		return nil
	}
	if n.Kind == sexp.List {
		return n
	}
	if n.Kind == sexp.Quote && len(n.Children) == 1 {
		return unwrapList(n.Children[0])
	}
	return nil
}

// constructorHeads are the heads whose next forms are data elements.
var constructorHeads = map[string]bool{
	"list":                     true,
	"list*":                    true,
	"append":                   true,
	"cons":                     true,
	"cons*":                    true,
	"specifications->packages": true,
	"specifications->manifest": true,
}

// dataNodes returns the elements of a list past a leading constructor
// such as list or append. It is the config package's equivalent of
// sexp's dataForms, which is unexported.
func dataNodes(list *sexp.Node) []*sexp.Node {
	if list == nil || list.Kind != sexp.List {
		return nil
	}
	forms := list.Forms()
	if len(forms) > 0 && forms[0].Kind == sexp.Symbol && constructorHeads[forms[0].Text] {
		return forms[1:]
	}
	return forms
}

func isServiceForm(n *sexp.Node) bool {
	if n == nil || n.Kind != sexp.List {
		return false
	}
	switch n.Head() {
	case "service", "simple-service":
		return true
	case "udev-rules-service", "extra-special-file":
		// 这两个构造器返回一个 <service>，条目语义与 (service …) 相同；
		// 配置体不是 <type>-configuration 记录，行内没有可建模的字段。
		return true
	}
	return false
}

// ServiceInstanceName names an entry for display, sorting and toggle identity.
// An ordinary service uses its type, an extension its instance name.
func ServiceInstanceName(n *sexp.Node) string {
	if n == nil {
		return ""
	}
	forms := n.Forms()
	if len(forms) < 2 {
		return ""
	}
	head := n.Head()
	switch head {
	case "service":
		return forms[1].Text
	case "simple-service", "udev-rules-service":
		target := forms[1]
		if target.Kind == sexp.Quote && len(target.Children) == 1 {
			target = target.Children[0]
		}
		return target.Text
	case "extra-special-file":
		// 实例名是目标路径（"/etc/libvirt/qemu.conf"），字符串节点的
		// Value 是裸文本，Text 带引号。
		target := forms[1]
		if v, ok := target.Value(); ok {
			return v
		}
		return target.Text
	}
	return ""
}

// ServiceTypeName returns the declared or extended type, or the constructor
// for udev-rules-service and extra-special-file.
func ServiceTypeName(n *sexp.Node) string {
	if n == nil || n.Kind != sexp.List {
		return ""
	}
	forms := n.Forms()
	switch n.Head() {
	case "service":
		if len(forms) >= 2 {
			return forms[1].Text
		}
	case "simple-service":
		if len(forms) >= 3 {
			target := forms[2]
			if target.Kind == sexp.Quote && len(target.Children) == 1 {
				target = target.Children[0]
			}
			return target.Text
		}
	case "udev-rules-service", "extra-special-file":
		// 构造器本身就是类型：没有 <type>-configuration 记录可解析。
		return n.Head()
	}
	return ""
}

func isUserAccountForm(n *sexp.Node) bool {
	return n != nil && n.Kind == sexp.List && n.Head() == "user-account"
}

// isFileSystemForm reports whether n is one (file-system …) record.
func isFileSystemForm(n *sexp.Node) bool {
	return n != nil && n.Kind == sexp.List && n.Head() == "file-system"
}

func isChannelForm(n *sexp.Node) bool {
	return n != nil && n.Kind == sexp.List && n.Head() == "channel"
}

func allKind(nodes []*sexp.Node, pred func(*sexp.Node) bool) bool {
	if len(nodes) == 0 {
		return false
	}
	for _, n := range nodes {
		if !pred(n) {
			return false
		}
	}
	return true
}

func allStrings(nodes []*sexp.Node) bool {
	for _, n := range nodes {
		if n.Kind != sexp.String {
			return false
		}
	}
	return len(nodes) > 0
}

func allSymbols(nodes []*sexp.Node) bool {
	for _, n := range nodes {
		if n.Kind != sexp.Symbol {
			return false
		}
	}
	return len(nodes) > 0
}

func allPairs(nodes []*sexp.Node) bool {
	for _, n := range nodes {
		if n.Kind != sexp.List {
			return false
		}
		forms := n.Forms()
		if len(forms) != 3 || forms[1].Kind != sexp.Symbol || forms[1].Text != "." {
			return false
		}
		// The key is a string or a symbol; the value is any data element,
		// as a machine archive's numbers, booleans and nested lists are.
		if kind := forms[0].Kind; kind != sexp.String && kind != sexp.Symbol {
			return false
		}
	}
	return len(nodes) > 0
}

func symbolText(n *sexp.Node) string {
	if n == nil {
		return ""
	}
	switch n.Kind {
	case sexp.Symbol, sexp.String, sexp.Number, sexp.Bool, sexp.Char:
		return n.Text
	case sexp.Quote:
		if len(n.Children) == 1 {
			return symbolText(n.Children[0])
		}
	}
	return ""
}

func unquoteSymbol(n *sexp.Node) string {
	if n == nil {
		return ""
	}
	if n.Kind == sexp.Quote && len(n.Children) == 1 {
		n = n.Children[0]
	}
	switch n.Kind {
	case sexp.Symbol, sexp.String:
		if n.Kind == sexp.String {
			if v, ok := n.Value(); ok {
				return v
			}
		}
		return n.Text
	}
	return ""
}

func stringField(n *sexp.Node, field string) string {
	if n == nil {
		return ""
	}
	form := n.Find(field)
	if form == nil {
		return ""
	}
	forms := form.Forms()
	if len(forms) < 2 {
		return ""
	}
	v := forms[1]
	if v.Kind == sexp.String {
		if s, ok := v.Value(); ok {
			return s
		}
		return ""
	}
	return symbolText(v)
}

func boolField(n *sexp.Node, field string) bool {
	form := n.Find(field)
	if form == nil {
		return false
	}
	forms := form.Forms()
	if len(forms) < 2 {
		return false
	}
	v := forms[1]
	return v.Kind == sexp.Bool && (strings.EqualFold(v.Text, "#t") || strings.EqualFold(v.Text, "#true"))
}

func numberField(n *sexp.Node, field string) int {
	form := n.Find(field)
	if form == nil {
		return 0
	}
	forms := form.Forms()
	if len(forms) < 2 || forms[1].Kind != sexp.Number {
		return 0
	}
	var v int
	if _, err := fmt.Sscanf(forms[1].Text, "%d", &v); err != nil {
		return 0
	}
	return v
}

// isChannelTailList 识别 (cons* (channel …) … %default-channels) 这类
// 频道表：(channel …) 之外只剩 % 前缀的频道引用符号。cons* 是 Guix
// 频道文件的标准写法，尾巴是引用不是数据条目。
func isChannelTailList(list *sexp.Node, items []*sexp.Node) bool {
	if len(items) == 0 {
		return false
	}
	switch list.Head() {
	case "cons*", "append", "list", "list*", "cons":
	default:
		return false
	}
	channels, refs := 0, 0
	for _, item := range items {
		switch {
		case isChannelForm(item):
			channels++
		case item.Kind == sexp.Symbol && strings.HasPrefix(item.Text, "%"):
			refs++
		default:
			return false
		}
	}
	return channels > 0 && refs > 0
}
