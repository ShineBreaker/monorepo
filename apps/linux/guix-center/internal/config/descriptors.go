// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// descriptor is the complete parse of one module.scm. The public Module
// holds what the interface needs; collections, settings, actions and
// statuses stay available to the model and to tests.
type descriptor struct {
	Module      Module
	AttachTo    string
	Collections []descriptorCollection
	Settings    []descriptorSetting
	Actions     []DescriptorAction
	Statuses    []DescriptorStatus
}

type descriptorCollection struct {
	Kind    Kind
	File    string
	Define  string
	Title   map[string]string
	Default bool
	Domain  string // "network", "desktop" or "system"
}

type descriptorSetting struct {
	Kind    string // "scalar", "alist" or "toggle"
	File    string
	Define  string
	Field   []string
	Ref     string
	Title   map[string]string
	Options []string
	Type    ValueType
}

// DescriptorAction is one action button of a descriptor.
type DescriptorAction struct {
	ID         string
	Title      map[string]string
	Command    []string
	Privileged bool
	Confirm    map[string]string
}

// DescriptorStatus is one status card of a descriptor.
type DescriptorStatus struct {
	ID         string
	Title      map[string]string
	Command    []string
	Privileged bool
	Parse      []string
}

func loadDescriptorFiles(dir string) ([]*descriptor, []Issue, error) {
	info, err := os.Stat(dir)
	if err != nil {
		if os.IsNotExist(err) {
			return nil, nil, fmt.Errorf("%s: %w", dir, errs.ErrNotFound)
		}
		return nil, nil, err
	}
	if !info.IsDir() {
		return nil, nil, fmt.Errorf("%s 不是目录: %w", dir, errs.ErrValidation)
	}
	root, err := os.OpenRoot(dir)
	if err != nil {
		return nil, nil, err
	}
	defer root.Close()
	return readDescriptors(root, ".")
}

// readDescriptors confines source reads to the opened repository (or the
// caller's standalone descriptor directory). Module.File retains the path
// used by existing callers for source locations.
func readDescriptors(root *os.Root, dir string) ([]*descriptor, []Issue, error) {
	var paths []string
	var issues []Issue
	err := fs.WalkDir(root.FS(), dir, func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			if path == dir {
				return err
			}
			issues = append(issues, issueOf(filepath.Join(root.Name(), path), err))
		} else if !d.IsDir() && d.Name() == "module.scm" {
			paths = append(paths, path)
		}
		return nil
	})
	if err != nil {
		return nil, nil, err
	}
	sort.Strings(paths)
	var descriptors []*descriptor
	for _, rel := range paths {
		path := filepath.Join(root.Name(), rel)
		file, err := readFile(root, rel)
		if err != nil {
			issues = append(issues, issueOf(path, err))
			continue
		}
		d, di, err := parseDescriptor(path, file.Src)
		if err != nil {
			issues = append(issues, issueOf(path, err))
			continue
		}
		issues = append(issues, di...)
		probeDescriptorAssets(root, d)
		descriptors = append(descriptors, d)
	}
	return descriptors, issues, nil
}

func loadDescriptorModules(dir string) ([]Module, error) {
	descriptors, _, err := loadDescriptorFiles(dir)
	if err != nil {
		return nil, err
	}
	modules := make([]Module, 0, len(descriptors))
	for _, d := range descriptors {
		modules = append(modules, d.Module)
	}
	return modules, nil
}

func parseDescriptor(path string, src *sexp.Source) (*descriptor, []Issue, error) {
	var form *sexp.Node
	for _, f := range src.Root.Forms() {
		if f.IsList("guix-center-module") {
			form = f
			break
		}
	}
	if form == nil {
		return nil, nil, fmt.Errorf("%s 没有 guix-center-module: %w", path, errs.ErrUnsupportedShape)
	}
	d := &descriptor{Module: Module{File: path}}
	var issues []Issue
	addIssue := func(n *sexp.Node, format string, args ...any) {
		line, col := src.LineCol(n.Start)
		issues = append(issues, Issue{File: path, Line: line, Col: col, Message: fmt.Sprintf(format, args...)})
	}
	forms := form.Forms()
	for _, item := range forms[1:] {
		if item.Kind != sexp.List {
			addIssue(item, "说明书键必须是列表")
			continue
		}
		key := item.Head()
		value := fieldValue(item)
		switch key {
		case "id":
			d.Module.ID = unquoteSymbol(value)
		case "title":
			d.Module.Title = parseLanguageMap(item)
		case "group":
			d.Module.Group = unquoteSymbol(value)
		case "order":
			d.Module.Order = numberField(form, "order")
		case "icon":
			d.Module.Icon = descriptorString(value)
		case "help":
			d.Module.Help = descriptorString(value)
		case "attach-to":
			d.AttachTo = unquoteSymbol(value)
			d.Module.AttachTo = d.AttachTo
		case "collections":
			cols, colIssues := parseDescriptorCollections(path, value, src)
			d.Collections = append(d.Collections, cols...)
			issues = append(issues, colIssues...)
		case "settings":
			sets, setIssues := parseDescriptorSettings(path, value, src)
			d.Settings = append(d.Settings, sets...)
			issues = append(issues, setIssues...)
		case "actions":
			actions, actionIssues := parseDescriptorActions(path, value, src)
			d.Actions = append(d.Actions, actions...)
			issues = append(issues, actionIssues...)
		case "status":
			statuses, statusIssues := parseDescriptorStatuses(path, value, src)
			d.Statuses = append(d.Statuses, statuses...)
			issues = append(issues, statusIssues...)
		case "scripts":
			scripts, scriptIssues := parseDescriptorScripts(path, value, src)
			d.Module.Scripts = append(d.Module.Scripts, scripts...)
			issues = append(issues, scriptIssues...)
		case "secrets":
			secrets, secretIssues := parseDescriptorSecrets(path, value, src)
			d.Module.Secrets = append(d.Module.Secrets, secrets...)
			issues = append(issues, secretIssues...)
		default:
			addIssue(item, "无法识别的说明书键 %q", key)
		}
	}
	if d.Module.ID == "" {
		d.Module.ID = filepath.Base(filepath.Dir(path))
	}
	return d, issues, nil
}

func parseLanguageMap(title *sexp.Node) map[string]string {
	out := make(map[string]string)
	if title == nil {
		return out
	}
	if title.Kind == sexp.String {
		if v, ok := title.Value(); ok {
			out[""] = v
		}
		return out
	}
	list := unwrapList(title)
	if list == nil {
		return out
	}
	if forms := list.Forms(); len(forms) >= 2 && forms[1].Kind == sexp.String {
		if value, ok := forms[1].Value(); ok {
			out[""] = value
			return out
		}
	}
	for _, item := range dataNodes(list) {
		if item.Kind != sexp.List {
			continue
		}
		forms := item.Forms()
		if len(forms) < 2 {
			continue
		}
		lang := strings.TrimPrefix(forms[0].Text, "#:")
		if forms[1].Kind != sexp.String {
			continue
		}
		if value, ok := forms[1].Value(); ok {
			out[lang] = value
		}
	}
	return out
}

func pickLanguage(m map[string]string) string {
	if m == nil {
		return ""
	}
	for _, key := range []string{"zh-CN", "zh", "en", ""} {
		if value, ok := m[key]; ok && value != "" {
			return value
		}
	}
	keys := make([]string, 0, len(m))
	for key := range m {
		keys = append(keys, key)
	}
	sort.Strings(keys)
	for _, key := range keys {
		if m[key] != "" {
			return m[key]
		}
	}
	return ""
}

func descriptorString(n *sexp.Node) string {
	if n == nil {
		return ""
	}
	if n.Kind == sexp.String {
		if v, ok := n.Value(); ok {
			return v
		}
	}
	return unquoteSymbol(n)
}

func parseDescriptorCollections(path string, value *sexp.Node, src *sexp.Source) ([]descriptorCollection, []Issue) {
	var collections []descriptorCollection
	var issues []Issue
	addIssue := func(n *sexp.Node, format string, args ...any) {
		line, col := src.LineCol(n.Start)
		issues = append(issues, Issue{File: path, Line: line, Col: col, Message: fmt.Sprintf(format, args...)})
	}
	list := unwrapList(value)
	if list == nil {
		if value != nil {
			addIssue(value, "collections 必须是列表")
		}
		return nil, issues
	}
	for _, item := range dataNodes(list) {
		if item.Kind != sexp.List {
			addIssue(item, "集合说明必须是列表")
			continue
		}
		kind := Kind(item.Head())
		switch kind {
		case Packages, Services, Strings, Alist, Users, Channels:
		default:
			addIssue(item, "无法识别的集合类型 %q", item.Head())
			continue
		}
		c := descriptorCollection{Kind: kind, Title: map[string]string{}}
		for _, field := range item.Forms()[1:] {
			if field.Kind != sexp.List {
				addIssue(field, "集合字段必须是列表")
				continue
			}
			switch field.Head() {
			case "file":
				c.File = descriptorString(fieldValue(field))
			case "define":
				c.Define = normalizeDefine(descriptorString(fieldValue(field)))
			case "title":
				c.Title = parseLanguageMap(field)
			case "default":
				c.Default = boolField(item, "default")
			case "domain":
				c.Domain = descriptorString(fieldValue(field))
				switch c.Domain {
				case "", "network", "desktop", "system":
				default:
					addIssue(field, "domain %q 不是 network、desktop 或 system", c.Domain)
				}
			default:
				addIssue(field, "无法识别的集合字段 %q", field.Head())
			}
		}
		collections = append(collections, c)
	}
	return collections, issues
}

func normalizeDefine(name string) string {
	name = strings.TrimSpace(name)
	if name == "" {
		return ""
	}
	if !strings.HasPrefix(name, "%") {
		name = "%" + name
	}
	return name
}

func parseDescriptorSettings(path string, value *sexp.Node, src *sexp.Source) ([]descriptorSetting, []Issue) {
	var settings []descriptorSetting
	var issues []Issue
	addIssue := func(n *sexp.Node, format string, args ...any) {
		line, col := src.LineCol(n.Start)
		issues = append(issues, Issue{File: path, Line: line, Col: col, Message: fmt.Sprintf(format, args...)})
	}
	list := unwrapList(value)
	if list == nil {
		if value != nil {
			addIssue(value, "settings 必须是列表")
		}
		return nil, issues
	}
	for _, item := range dataNodes(list) {
		if item.Kind != sexp.List {
			addIssue(item, "设置项必须是列表")
			continue
		}
		set := descriptorSetting{Kind: item.Head(), Title: map[string]string{}}
		switch set.Kind {
		case "scalar", "alist", "toggle":
		default:
			addIssue(item, "无法识别的设置类型 %q", set.Kind)
			continue
		}
		for _, field := range item.Forms()[1:] {
			if field.Kind != sexp.List {
				addIssue(field, "设置字段必须是列表")
				continue
			}
			switch field.Head() {
			case "file":
				set.File = descriptorString(fieldValue(field))
			case "define":
				set.Define = normalizeDefine(descriptorString(fieldValue(field)))
			case "field":
				set.Field = parseFieldPath(field)
			case "ref":
				set.Ref = normalizeDefine(descriptorString(fieldValue(field)))
			case "title":
				set.Title = parseLanguageMap(field)
			case "options":
				set.Options = parseStringList(fieldValue(field))
			case "type":
				set.Type = ValueType(unquoteSymbol(fieldValue(field)))
			default:
				addIssue(field, "无法识别的设置字段 %q", field.Head())
			}
		}
		settings = append(settings, set)
	}
	return settings, issues
}

func parseFieldPath(field *sexp.Node) []string {
	if field == nil {
		return nil
	}
	forms := field.Forms()
	if len(forms) < 2 {
		return nil
	}
	var path []string
	appendPath := func(n *sexp.Node) {
		if n.Kind == sexp.Quote && len(n.Children) == 1 {
			n = n.Children[0]
		}
		if n.Kind == sexp.List {
			for _, item := range dataNodes(n) {
				if name := unquoteSymbol(item); name != "" {
					path = append(path, name)
				}
			}
			return
		}
		if name := unquoteSymbol(n); name != "" {
			path = append(path, name)
		}
	}
	for _, form := range forms[1:] {
		appendPath(form)
	}
	return path
}

func parseStringList(value *sexp.Node) []string {
	list := unwrapList(value)
	if list == nil {
		return nil
	}
	var out []string
	for _, item := range dataNodes(list) {
		if item.Kind != sexp.String {
			continue
		}
		if v, ok := item.Value(); ok {
			out = append(out, v)
		}
	}
	return out
}

func parseDescriptorActions(path string, value *sexp.Node, src *sexp.Source) ([]DescriptorAction, []Issue) {
	var actions []DescriptorAction
	var issues []Issue
	addIssue := func(n *sexp.Node, format string, args ...any) {
		line, col := src.LineCol(n.Start)
		issues = append(issues, Issue{File: path, Line: line, Col: col, Message: fmt.Sprintf(format, args...)})
	}
	list := unwrapList(value)
	if list == nil {
		if value != nil {
			addIssue(value, "actions 必须是列表")
		}
		return nil, issues
	}
	for _, item := range dataNodes(list) {
		if item.Kind != sexp.List || item.Head() != "action" {
			addIssue(item, "动作必须是 (action …)")
			continue
		}
		action := DescriptorAction{Title: map[string]string{}, Confirm: map[string]string{}}
		for _, field := range item.Forms()[1:] {
			if field.Kind != sexp.List {
				addIssue(field, "动作字段必须是列表")
				continue
			}
			switch field.Head() {
			case "id":
				action.ID = unquoteSymbol(fieldValue(field))
			case "title":
				action.Title = parseLanguageMap(field)
			case "command":
				action.Command = parseCommand(field)
			case "privileged?":
				action.Privileged = boolField(item, "privileged?")
			case "confirm":
				action.Confirm = parseLanguageMap(field)
			default:
				addIssue(field, "无法识别的动作字段 %q", field.Head())
			}
		}
		actions = append(actions, action)
	}
	return actions, issues
}

func parseDescriptorStatuses(path string, value *sexp.Node, src *sexp.Source) ([]DescriptorStatus, []Issue) {
	var statuses []DescriptorStatus
	var issues []Issue
	addIssue := func(n *sexp.Node, format string, args ...any) {
		line, col := src.LineCol(n.Start)
		issues = append(issues, Issue{File: path, Line: line, Col: col, Message: fmt.Sprintf(format, args...)})
	}
	list := unwrapList(value)
	if list == nil {
		if value != nil {
			addIssue(value, "status 必须是列表")
		}
		return nil, issues
	}
	for _, item := range dataNodes(list) {
		if item.Kind != sexp.List || item.Head() != "status" {
			addIssue(item, "状态卡必须是 (status …)")
			continue
		}
		status := DescriptorStatus{Title: map[string]string{}}
		for _, field := range item.Forms()[1:] {
			if field.Kind != sexp.List {
				addIssue(field, "状态字段必须是列表")
				continue
			}
			switch field.Head() {
			case "id":
				status.ID = unquoteSymbol(fieldValue(field))
			case "title":
				status.Title = parseLanguageMap(field)
			case "command":
				status.Command = parseCommand(field)
			case "privileged?":
				status.Privileged = boolField(item, "privileged?")
			case "parse":
				for _, part := range field.Forms()[1:] {
					status.Parse = append(status.Parse, descriptorString(part))
				}
			default:
				addIssue(field, "无法识别的状态字段 %q", field.Head())
			}
		}
		statuses = append(statuses, status)
	}
	return statuses, issues
}

// userHomeDir resolves the ~ prefix of descriptor secret paths. It is a
// variable so tests can point it at a temporary directory.
var userHomeDir = os.UserHomeDir

// probeDescriptorAssets fills the in-place state of the scripts and secrets
// a descriptor declares. It only stats paths: a secret's content is never
// read.
func probeDescriptorAssets(root *os.Root, d *descriptor) {
	for i := range d.Module.Scripts {
		script := &d.Module.Scripts[i]
		info, err := root.Stat(script.Path)
		if err != nil {
			continue
		}
		script.Exists = info.Mode().IsRegular()
		script.Executable = script.Exists && info.Mode()&0o111 != 0
	}
	for i := range d.Module.Secrets {
		secret := &d.Module.Secrets[i]
		switch {
		case strings.HasPrefix(secret.Path, "~/"):
			home, err := userHomeDir()
			if err != nil {
				continue
			}
			_, err = os.Stat(filepath.Join(home, secret.Path[2:]))
			secret.Present = err == nil
		case filepath.IsAbs(secret.Path):
			_, err := os.Stat(secret.Path)
			secret.Present = err == nil
		default:
			_, err := root.Stat(secret.Path)
			secret.Present = err == nil
		}
	}
}

// repoRelativePath validates a descriptor path that must stay inside the
// repository and returns it cleaned and slash-separated.
func repoRelativePath(path string) (string, error) {
	if filepath.IsAbs(path) {
		return "", fmt.Errorf("%s 是绝对路径: %w", path, errs.ErrValidation)
	}
	clean := filepath.Clean(path)
	if clean == ".." || strings.HasPrefix(clean, "../") {
		return "", fmt.Errorf("%s 在仓库之外: %w", path, errs.ErrValidation)
	}
	return filepath.ToSlash(clean), nil
}

// externalSecretPath reports whether a secret path names a location outside
// the repository: an absolute path or one under the user's home directory.
func externalSecretPath(path string) bool {
	return filepath.IsAbs(path) || strings.HasPrefix(path, "~/")
}

func parseDescriptorScripts(path string, value *sexp.Node, src *sexp.Source) ([]DescriptorScript, []Issue) {
	var scripts []DescriptorScript
	var issues []Issue
	addIssue := func(n *sexp.Node, format string, args ...any) {
		line, col := src.LineCol(n.Start)
		issues = append(issues, Issue{File: path, Line: line, Col: col, Message: fmt.Sprintf(format, args...)})
	}
	list := unwrapList(value)
	if list == nil {
		if value != nil {
			addIssue(value, "scripts 必须是列表")
		}
		return nil, issues
	}
	for _, item := range dataNodes(list) {
		if item.Kind != sexp.List || item.Head() != "script" {
			addIssue(item, "脚本必须是 (script …)")
			continue
		}
		script := DescriptorScript{Title: map[string]string{}, Doc: map[string]string{}}
		var pathNode *sexp.Node
		for _, field := range item.Forms()[1:] {
			if field.Kind != sexp.List {
				addIssue(field, "脚本字段必须是列表")
				continue
			}
			switch field.Head() {
			case "id":
				script.ID = unquoteSymbol(fieldValue(field))
			case "title":
				script.Title = parseLanguageMap(field)
			case "path":
				pathNode = field
				script.Path = descriptorString(fieldValue(field))
			case "doc":
				script.Doc = parseLanguageMap(field)
			default:
				addIssue(field, "无法识别的脚本字段 %q", field.Head())
			}
		}
		if script.Path == "" {
			addIssue(item, "脚本缺少 path")
			continue
		}
		clean, err := repoRelativePath(script.Path)
		if err != nil {
			addIssue(pathNode, "脚本路径 %q 无效: %v", script.Path, err)
			continue
		}
		script.Path = clean
		if script.ID == "" {
			script.ID = filepath.Base(script.Path)
		}
		scripts = append(scripts, script)
	}
	return scripts, issues
}

func parseDescriptorSecrets(path string, value *sexp.Node, src *sexp.Source) ([]DescriptorSecret, []Issue) {
	var secrets []DescriptorSecret
	var issues []Issue
	addIssue := func(n *sexp.Node, format string, args ...any) {
		line, col := src.LineCol(n.Start)
		issues = append(issues, Issue{File: path, Line: line, Col: col, Message: fmt.Sprintf(format, args...)})
	}
	list := unwrapList(value)
	if list == nil {
		if value != nil {
			addIssue(value, "secrets 必须是列表")
		}
		return nil, issues
	}
	for _, item := range dataNodes(list) {
		if item.Kind != sexp.List || item.Head() != "secret" {
			addIssue(item, "密钥材料必须是 (secret …)")
			continue
		}
		secret := DescriptorSecret{Title: map[string]string{}, Doc: map[string]string{}}
		var pathNode, kindNode *sexp.Node
		for _, field := range item.Forms()[1:] {
			if field.Kind != sexp.List {
				addIssue(field, "密钥材料字段必须是列表")
				continue
			}
			switch field.Head() {
			case "id":
				secret.ID = unquoteSymbol(fieldValue(field))
			case "title":
				secret.Title = parseLanguageMap(field)
			case "path":
				pathNode = field
				secret.Path = descriptorString(fieldValue(field))
			case "kind":
				kindNode = field
				secret.Kind = unquoteSymbol(fieldValue(field))
			case "doc":
				secret.Doc = parseLanguageMap(field)
			default:
				addIssue(field, "无法识别的密钥材料字段 %q", field.Head())
			}
		}
		if secret.Path == "" {
			addIssue(item, "密钥材料缺少 path")
			continue
		}
		if externalSecretPath(secret.Path) {
			if filepath.IsAbs(secret.Path) {
				secret.Path = filepath.Clean(secret.Path)
			}
		} else {
			clean, err := repoRelativePath(secret.Path)
			if err != nil {
				addIssue(pathNode, "密钥材料路径 %q 无效: %v", secret.Path, err)
				continue
			}
			secret.Path = clean
		}
		if secret.Kind != "" && secret.Kind != "key" && secret.Kind != "ciphertext" && secret.Kind != "sops" {
			addIssue(kindNode, "无法识别的密钥类型 %q", secret.Kind)
			secret.Kind = ""
		}
		if secret.ID == "" {
			secret.ID = filepath.Base(secret.Path)
		}
		secrets = append(secrets, secret)
	}
	return secrets, issues
}
func parseCommand(field *sexp.Node) []string {
	if field == nil {
		return nil
	}
	forms := field.Forms()
	if len(forms) < 2 {
		return nil
	}
	if len(forms) == 2 && forms[1].Kind == sexp.String {
		if v, ok := forms[1].Value(); ok {
			return []string{v}
		}
		return nil
	}
	if len(forms) == 2 {
		if list := unwrapList(forms[1]); list != nil {
			var out []string
			for _, item := range dataNodes(list) {
				if item.Kind != sexp.String {
					continue
				}
				if v, ok := item.Value(); ok {
					out = append(out, v)
				}
			}
			return out
		}
	}
	var out []string
	for _, item := range forms[1:] {
		if item.Kind != sexp.String {
			continue
		}
		if v, ok := item.Value(); ok {
			out = append(out, v)
		}
	}
	return out
}

func applyDescriptorCollections(m *Model, descriptors []*descriptor) {
	for _, d := range descriptors {
		for _, dc := range d.Collections {
			found := false
			for i := range m.Collections {
				c := &m.Collections[i]
				if c.File != dc.File || c.Define != dc.Define || c.Kind != dc.Kind {
					continue
				}
				if title := pickLanguage(dc.Title); title != "" {
					c.Title = title
				}
				c.Default = dc.Default
				c.Descriptor = d.Module.ID
				if dc.Domain != "" {
					c.Domain = dc.Domain
				}
				found = true
			}
			if !found {
				m.Issues = append(m.Issues, Issue{
					File:    d.Module.File,
					Message: fmt.Sprintf("说明书 %s 指向的集合不存在: %s#%s", d.Module.ID, dc.File, dc.Define),
				})
			}
		}
	}
}

// attachMachineArchives gives the machine board every (define %machine '…)
// alist of the repository. The archive file is chosen by the repository's
// machine selector at load time, so no descriptor collection can name a
// fixed path for it; the board is the section descriptor whose id is
// machines. A repository without that section keeps the archives
// unattached, and a descriptor that already claims an archive keeps its
// own title.
func attachMachineArchives(m *Model, descriptors []*descriptor) {
	for _, d := range descriptors {
		if d.Module.ID != machineSectionID || d.AttachTo != "section" {
			continue
		}
		for i := range m.Collections {
			c := &m.Collections[i]
			if c.Kind != Alist || c.Define != machineDefine || c.Descriptor != "" {
				continue
			}
			c.Descriptor = d.Module.ID
			if id, ok := pairValue(c.Pairs, "id"); ok && id != "" {
				c.Title = id
			}
		}
	}
}

const (
	machineSectionID = "machines"
	machineDefine    = "%machine"
)

// pairValue returns the text of the first pair whose key is key.
func pairValue(pairs []sexp.Pair, key string) (string, bool) {
	for _, p := range pairs {
		if p.Key.Value == key {
			return p.Value.Value, true
		}
	}
	return "", false
}

func applyDescriptorSettings(m *Model, descriptors []*descriptor) {
	for _, d := range descriptors {
		for _, ds := range d.Settings {
			switch ds.Kind {
			case "scalar":
				field := findDescriptorField(m, ds)
				if field == nil {
					field = addDescriptorField(m, ds)
				}
				if field == nil {
					m.Issues = append(m.Issues, Issue{
						File:    d.Module.File,
						Message: fmt.Sprintf("说明书 %s 指向的字段不存在: %s#%s/%s", d.Module.ID, ds.File, ds.Define, strings.Join(ds.Field, "/")),
					})
					continue
				}
				if title := pickLanguage(ds.Title); title != "" {
					field.Title = title
				}
				field.Descriptor = d.Module.ID
				if ds.Type != "" {
					field.Type = ds.Type
				}
				if len(ds.Options) > 0 {
					field.Options = append([]string(nil), ds.Options...)
					field.Type = Enum
				}
			case "alist":
				found := false
				for i := range m.Collections {
					c := &m.Collections[i]
					if c.File == ds.File && c.Define == ds.Define && c.Kind == Alist {
						if title := pickLanguage(ds.Title); title != "" {
							c.Title = title
						}
						c.Descriptor = d.Module.ID
						found = true
					}
				}
				if !found {
					m.Issues = append(m.Issues, Issue{
						File:    d.Module.File,
						Message: fmt.Sprintf("说明书 %s 指向的键值表不存在: %s#%s", d.Module.ID, ds.File, ds.Define),
					})
				}
			}
		}
	}
}

func findDescriptorField(m *Model, ds descriptorSetting) *Field {
	if len(ds.Field) == 0 {
		return nil
	}
	for i := range m.Fields {
		f := &m.Fields[i]
		defineField := len(f.Path) >= 2 && f.Path[0] == "define"
		// A field whose value is a symbol belongs to the define's file,
		// not to the entry the descriptor names; the define path then
		// identifies it across files.
		if f.File != ds.File && !(defineField && ds.Define != "" && f.Path[1] == ds.Define) {
			continue
		}
		if ds.Define != "" {
			if !defineField || f.Path[1] != ds.Define {
				continue
			}
		}
		if !pathSuffix(f.Path, ds.Field) {
			continue
		}
		return f
	}
	return nil
}

func pathSuffix(path, suffix []string) bool {
	if len(suffix) > len(path) {
		return false
	}
	offset := len(path) - len(suffix)
	for i := range suffix {
		if path[offset+i] != suffix[i] {
			return false
		}
	}
	return true
}

func addDescriptorField(m *Model, ds descriptorSetting) *Field {
	if len(ds.Field) == 0 {
		return nil
	}
	f := m.Files[ds.File]
	if f == nil || f.Src == nil {
		return nil
	}
	var node *sexp.Node
	path := []string{"define", ds.Define}
	if ds.Define != "" {
		define := f.Src.Root.Define(ds.Define)
		_, node = define.VariableDefinition()
		for i, head := range ds.Field {
			if node == nil {
				break
			}
			node = node.Find(head)
			if i == len(ds.Field)-1 && node != nil {
				node = fieldValue(node)
			}
		}
	}
	if node == nil {
		return nil
	}
	path = append(path, ds.Field...)
	field := newField(ds.File, path, node, f.Data, ds.Options)
	m.Fields = append(m.Fields, field)
	return &m.Fields[len(m.Fields)-1]
}

func applyDescriptorToggles(m *Model, descriptors []*descriptor) {
	for _, d := range descriptors {
		for _, ds := range d.Settings {
			if ds.Kind != "toggle" {
				continue
			}
			found := false
			for i := range m.Toggles {
				t := &m.Toggles[i]
				if t.File != ds.File || t.Target != ds.Ref {
					continue
				}
				if title := pickLanguage(ds.Title); title != "" {
					t.Title = title
				}
				t.Descriptor = d.Module.ID
				found = true
			}
			if !found {
				m.Issues = append(m.Issues, Issue{
					File:    d.Module.File,
					Message: fmt.Sprintf("说明书 %s 指向的开关不存在: %s#%s", d.Module.ID, ds.File, ds.Ref),
				})
			}
		}
	}
}
