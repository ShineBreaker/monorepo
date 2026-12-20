// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"bytes"
	"fmt"
	"io/fs"
	"path"
	"path/filepath"
	"slices"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

// simple_templates.go：7 类复杂服务的场景化确定性生成。
//
// 每个模板只做文本：一个合法的 S-expression、它需要的 Guile 模块和可选
// 配套文件。目标集合、条目说明、use-modules 补齐与字节写入都走仓库里已有
// 的最小改动路径（insertCollectionItem、insertDocBefore、ensureUseModules、
// m.change），所以写后重载能被模型立即结构化识别与编辑。
//
// 模板一律渲染单行：插入只给首行加缩进。落在字符串字面量里的多行内容由
// simpleQuote 转义成 \n；真的是多行代码的正文（激活脚本）由
// finishInsertedEntry 把续行对齐到条目所在行。

// simpleServiceEnvVarsType 是环境变量服务类型：探测追加与新建都按它认条目。
const simpleServiceEnvVarsType = "home-environment-variables-service-type"

// simpleModule 是一个待补齐的模块与条目从它引用的符号。符号只在文件用
// #:select 收窄了导入时才用得上：受限导入缺符号时 ensureUseModules 会把
// 它们补进 #:select。
type simpleModule struct {
	path     string
	bindings []string
}

// simpleDraft 是一份渲染结果：往已有条目的键值表追加，或在集合里插入一条
// 新条目。
type simpleDraft struct {
	coll     *Collection
	appendTo *int   // 非 nil 时往该条目的键值表追加，而不是插入新条目
	text     string // 追加的键值对，或新条目的 S-expression
	comment  string // 条目上方的 ";;" 说明，"" 表示不写
	summary  string // 变更说明
	modules  []simpleModule
	files    []ScaffoldFile
}

// findEnvVarsService 在 layer 层的服务集合里找已有的环境变量服务条目，返回
// 条目字节真正所在的集合与下标。layer 为 Shared 时不限层。
func (m *Model) findEnvVarsService(layer Layer) (string, int, bool) {
	if m == nil {
		return "", 0, false
	}
	for i := range m.Collections {
		c := &m.Collections[i]
		if c.Kind != Services || c.IsAssembly || c.Node == nil {
			continue
		}
		if layer != Shared && c.Layer != layer {
			continue
		}
		index, ok := envVarsIndex(c)
		if !ok {
			continue
		}
		owner, index, err := m.ServiceOwner(c.ID, index)
		if err != nil {
			continue
		}
		return owner.ID, index, true
	}
	return "", 0, false
}

// envVarsIndex 是集合里第一个环境变量服务条目的下标：类型是
// home-environment-variables-service-type，配置是键值表。
func envVarsIndex(c *Collection) (int, bool) {
	if c == nil {
		return 0, false
	}
	for i, entry := range c.Services {
		if ServiceTypeName(entry) != simpleServiceEnvVarsType {
			continue
		}
		if cfg := c.ServiceConfig(i); cfg != nil && cfg.Kind == ServicePairs {
			return i, true
		}
	}
	return 0, false
}

// planSimpleService 是 PlanSimpleService 的实现：渲染模板、插入条目、补齐
// 模块导入，返回不落盘的变更集。
func (m *Model) planSimpleService(collID string, spec SimpleServiceSpec) (SimpleServicePlan, error) {
	if m == nil || m.Repo == nil {
		return SimpleServicePlan{}, errs.ErrNotFound
	}
	if err := validateDocLine("服务说明", spec.Description); err != nil {
		return SimpleServicePlan{}, err
	}
	draft, err := m.simpleDraftFor(collID, spec)
	if err != nil {
		return SimpleServicePlan{}, err
	}
	return m.writeSimpleDraft(draft)
}

func (m *Model) simpleDraftFor(collID string, spec SimpleServiceSpec) (*simpleDraft, error) {
	switch spec.Kind {
	case SimpleFileMap:
		return m.simpleDraftFileMap(collID, spec)
	case SimpleEnvVars:
		return m.simpleDraftEnvVars(collID, spec)
	case SimpleShepherd:
		return m.simpleDraftShepherd(collID, spec)
	case SimpleUdev:
		return m.simpleDraftUdev(collID, spec)
	case SimpleActivation:
		return m.simpleDraftActivation(collID, spec)
	case SimpleGuixMirror:
		return m.simpleDraftGuixMirror(collID, spec)
	case SimpleHostsSpecial:
		return m.simpleDraftHostsSpecial(collID, spec)
	}
	return nil, fmt.Errorf("未知的服务模板 %q: %w", spec.Kind, errs.ErrValidation)
}

// simpleDraftFileMap 生成映射配置文件服务：etc、home-files 或 home-xdg 三种
// 作用域，目标表达式是内联 (plain-file …) 或指向仓库文件的 (local-file …)。
func (m *Model) simpleDraftFileMap(collID string, spec SimpleServiceSpec) (*simpleDraft, error) {
	c, err := m.simpleTarget(collID)
	if err != nil {
		return nil, err
	}
	name, err := simpleName("配置文件映射", spec.Name)
	if err != nil {
		return nil, err
	}
	target, err := simpleTargetPath("映射目标", spec.FileTarget)
	if err != nil {
		return nil, err
	}
	layer := spec.Layer
	if layer == Shared {
		layer = c.Layer
	}
	scope := strings.TrimSpace(spec.FileScope)
	if scope == "" {
		scope = "etc"
		if layer == Home {
			scope = "home-xdg"
		}
	}
	serviceType, serviceModule := "etc-service-type", "gnu services"
	switch scope {
	case "etc":
	case "home-files":
		serviceType, serviceModule = "home-files-service-type", "gnu home services"
	case "home-xdg":
		serviceType, serviceModule = "home-xdg-configuration-files-service-type", "gnu home services"
	default:
		return nil, fmt.Errorf("文件映射范围 %q 无效: %w", scope, errs.ErrValidation)
	}
	modules := addSimpleModule(nil, "gnu services", "simple-service")
	modules = addSimpleModule(modules, serviceModule, serviceType)

	var ref string
	var files []ScaffoldFile
	if spec.FileInline {
		ref = "(plain-file " + simpleQuote(path.Base(target)) + " " + simpleQuote(spec.FileContent) + ")"
		modules = addSimpleModule(modules, "guix gexp", "plain-file")
	} else {
		source := strings.TrimSpace(spec.FileSource)
		if source == "" {
			if !spec.CreateAsset {
				return nil, fmt.Errorf("配置文件来源为空: %w", errs.ErrValidation)
			}
			source = "files/rules/" + path.Base(target)
		}
		rel, err := simpleRepoPath("配置文件来源", source)
		if err != nil {
			return nil, err
		}
		local, err := simpleLocalFile(c, rel)
		if err != nil {
			return nil, err
		}
		ref = "(local-file " + simpleQuote(local) + ")"
		modules = addSimpleModule(modules, "guix gexp", "local-file")
		if spec.CreateAsset {
			files = append(files, ScaffoldFile{Path: rel, Data: []byte(spec.FileContent)})
		}
	}
	return &simpleDraft{
		coll: c,
		text: "(simple-service '" + name + " " + serviceType +
			" (list `(" + simpleQuote(target) + " ," + ref + ")))",
		comment: spec.Description,
		summary: "添加配置文件映射 " + target,
		modules: modules,
		files:   files,
	}, nil
}

// simpleDraftEnvVars 生成环境变量服务。没有给出实例名时优先追加到已有的
// home-environment-variables-service-type 条目里，找不到才新建 simple-service。
func (m *Model) simpleDraftEnvVars(collID string, spec SimpleServiceSpec) (*simpleDraft, error) {
	key, err := simpleLine("环境变量名", spec.EnvKey)
	if err != nil {
		return nil, err
	}
	value := spec.EnvValue
	if strings.ContainsAny(value, "\r\n") {
		return nil, fmt.Errorf("环境变量 %s 的值含换行: %w", key, errs.ErrValidation)
	}
	if spec.Name == "" {
		c, index, ok, err := m.envVarsAppendTarget(collID, spec.Layer)
		if err != nil {
			return nil, err
		}
		if ok {
			for _, pair := range c.ServiceConfig(index).Pairs {
				if pair.Key.Value == key {
					return nil, fmt.Errorf("环境变量 %s 已存在（跨所有分片检查）: %w", key, errs.ErrValidation)
				}
			}
			return &simpleDraft{
				coll:     c,
				appendTo: &index,
				text:     "(" + simpleQuote(key) + " . " + simpleQuote(value) + ")",
				comment:  spec.Description,
				summary:  "添加环境变量 " + key,
			}, nil
		}
	}
	c, err := m.simpleTarget(collID)
	if err != nil {
		return nil, err
	}
	name := strings.TrimSpace(spec.Name)
	if name == "" {
		// 已有条目探测不到、目标集合又确定时，用仓库里的惯用实例名。
		name = "environment-variables"
	}
	name, err = simpleName("环境变量服务", name)
	if err != nil {
		return nil, err
	}
	modules := addSimpleModule(nil, "gnu services", "simple-service")
	modules = addSimpleModule(modules, "gnu home services", simpleServiceEnvVarsType)
	return &simpleDraft{
		coll:    c,
		text:    "(simple-service '" + name + " " + simpleServiceEnvVarsType + " '((" + simpleQuote(key) + " . " + simpleQuote(value) + ")))",
		comment: spec.Description,
		summary: "添加环境变量服务 " + name,
		modules: modules,
	}, nil
}

// simpleDraftShepherd 生成 Shepherd 常驻守护或 shepherd-timer 定时任务。
func (m *Model) simpleDraftShepherd(collID string, spec SimpleServiceSpec) (*simpleDraft, error) {
	c, err := m.simpleTarget(collID)
	if err != nil {
		return nil, err
	}
	layer, err := simpleLayerOf(c, spec.Layer)
	if err != nil {
		return nil, err
	}
	name, err := simpleName("Shepherd 服务", spec.Name)
	if err != nil {
		return nil, err
	}
	provision := strings.TrimSpace(spec.Provision)
	if provision == "" {
		provision = name
	}
	provision, err = simpleName("守护进程名", provision)
	if err != nil {
		return nil, err
	}
	requirements, err := simpleSymbols("依赖服务", spec.Requirement)
	if err != nil {
		return nil, err
	}
	description := strings.TrimSpace(spec.Description)
	doc := description
	if doc == "" {
		doc = name
	}

	serviceType, serviceModule := "shepherd-root-service-type", "gnu services shepherd"
	if layer == Home {
		serviceType, serviceModule = "home-shepherd-service-type", "gnu home services shepherd"
	}
	modules := addSimpleModule(nil, "gnu services", "simple-service")
	modules = addSimpleModule(modules, serviceModule, serviceType)
	// #~ 与 #$ 是 (guix gexp) 注册的读取宏，条目用到它们就要这个模块。
	// 读取宏没有可 #:select 的名字，因此用该模块真实的导出符号 gexp 占位：
	// 导入未被收窄时它不起作用，被收窄时多出来的 #:select 也只是重复导入。
	modules = addSimpleModule(modules, "guix gexp", "gexp")

	var files []ScaffoldFile
	var argv []string
	if spec.CreateScript {
		script := strings.TrimSpace(spec.ScriptPath)
		if script == "" {
			script = "files/scripts/" + name
		}
		rel, err := simpleRepoPath("脚本路径", script)
		if err != nil {
			return nil, err
		}
		local, err := simpleLocalFile(c, rel)
		if err != nil {
			return nil, err
		}
		content := spec.ScriptContent
		if strings.TrimSpace(content) == "" {
			note := description
			if note == "" {
				note = name
			}
			content = "#!/bin/sh\nset -eu\n# " + note + "\n"
		} else if !strings.HasSuffix(content, "\n") {
			content += "\n"
		}
		files = append(files, ScaffoldFile{Path: rel, Data: []byte(content), Executable: true})
		argv = append(argv, "#$(local-file "+simpleQuote(local)+")")
		modules = addSimpleModule(modules, "guix gexp", "local-file")
	} else {
		command, err := simpleLine("启动命令", spec.Command)
		if err != nil {
			return nil, err
		}
		for _, field := range strings.Fields(command) {
			argv = append(argv, simpleQuote(field))
		}
	}
	run := "#~(make-forkexec-constructor (list " + strings.Join(argv, " ") + "))"

	var record string
	if spec.ShepherdTimer {
		schedule := strings.TrimSpace(spec.Schedule)
		if err := simpleForm("定时计划", schedule); err != nil {
			return nil, err
		}
		modules = addSimpleModule(modules, "gnu services shepherd", "shepherd-timer")
		record = "(shepherd-timer '(" + provision + ") " + schedule + " " + run +
			" #:documentation " + simpleQuote(doc)
		if len(requirements) > 0 {
			record += " #:requirement '(" + strings.Join(requirements, " ") + ")"
		}
		record += ")"
	} else {
		modules = addSimpleModule(modules, "gnu services shepherd", "shepherd-service")
		record = "(shepherd-service (provision '(" + provision + "))"
		if len(requirements) > 0 {
			record += " (requirement '(" + strings.Join(requirements, " ") + "))"
		}
		record += " (documentation " + simpleQuote(doc) + ")"
		record += " (start " + run + ")"
		record += " (stop #~(make-kill-destructor)))"
	}
	return &simpleDraft{
		coll:    c,
		text:    "(simple-service '" + name + " " + serviceType + " (list " + record + "))",
		comment: spec.Description,
		summary: "添加 Shepherd 服务 " + name,
		modules: modules,
		files:   files,
	}, nil
}

// simpleDraftUdev 生成 udev 规则条目：扩展 udev-service-type 的包，或者
// udev-rules-service 的规则文件 / 规则表达式。
func (m *Model) simpleDraftUdev(collID string, spec SimpleServiceSpec) (*simpleDraft, error) {
	c, err := m.simpleTarget(collID)
	if err != nil {
		return nil, err
	}
	if err := simpleSystemOnly("udev 规则", spec.Layer); err != nil {
		return nil, err
	}
	name, err := simpleName("udev 规则", spec.Name)
	if err != nil {
		return nil, err
	}
	expr := strings.TrimSpace(spec.UdevRuleExpr)
	if spec.UdevUsePackage {
		if !validSymbolToken(expr) {
			return nil, fmt.Errorf("udev 包 %q 不是合法符号: %w", expr, errs.ErrValidation)
		}
		modules := addSimpleModule(nil, "gnu services", "simple-service")
		modules = addSimpleModule(modules, "gnu services base", "udev-service-type")
		return &simpleDraft{
			coll:    c,
			text:    "(simple-service '" + name + " udev-service-type (list " + expr + "))",
			comment: spec.Description,
			summary: "添加 udev 规则 " + name,
			modules: modules,
		}, nil
	}
	modules := addSimpleModule(nil, "gnu services base", "udev-rules-service")
	var rules string
	if raw := strings.TrimSpace(spec.UdevRuleFile); raw != "" {
		file, err := simpleLine("udev 规则文件名", raw)
		if err != nil {
			return nil, err
		}
		if path.Base(file) != file {
			return nil, fmt.Errorf("udev 规则文件名 %q 只能是文件名，不含目录: %w", file, errs.ErrValidation)
		}
		rules = "(udev-rule " + simpleQuote(file) + " " + simpleQuote(expr) + ")"
		modules = addSimpleModule(modules, "gnu services base", "udev-rule")
	} else {
		if err := simpleForm("udev 规则表达式", expr); err != nil {
			return nil, err
		}
		rules = expr
	}
	text := "(udev-rules-service '" + name + " " + rules
	if len(spec.UdevGroups) > 0 {
		groups := make([]string, 0, len(spec.UdevGroups))
		for _, raw := range spec.UdevGroups {
			group, err := simpleLine("udev 组名", raw)
			if err != nil {
				return nil, err
			}
			groups = append(groups, simpleQuote(group))
		}
		text += " #:groups '(" + strings.Join(groups, " ") + ")"
	}
	return &simpleDraft{
		coll:    c,
		text:    text + ")",
		comment: spec.Description,
		summary: "添加 udev 规则 " + name,
		modules: modules,
	}, nil
}

// simpleDraftActivation 生成激活钩子服务：规范骨架是
// (with-imported-modules '((guix build utils)) #~(begin …))。
func (m *Model) simpleDraftActivation(collID string, spec SimpleServiceSpec) (*simpleDraft, error) {
	c, err := m.simpleTarget(collID)
	if err != nil {
		return nil, err
	}
	layer, err := simpleLayerOf(c, spec.Layer)
	if err != nil {
		return nil, err
	}
	name, err := simpleName("激活脚本", spec.Name)
	if err != nil {
		return nil, err
	}
	body := strings.TrimSpace(spec.ActivationBody)
	if body == "" {
		body = "#t"
	}
	if err := simpleForm("激活脚本正文", "(begin "+body+")"); err != nil {
		return nil, err
	}
	serviceType, serviceModule := "activation-service-type", "gnu services"
	if layer == Home {
		serviceType, serviceModule = "home-activation-service-type", "gnu home services"
	}
	modules := addSimpleModule(nil, "gnu services", "simple-service")
	modules = addSimpleModule(modules, serviceModule, serviceType)
	modules = addSimpleModule(modules, "guix gexp", "with-imported-modules")
	return &simpleDraft{
		coll: c,
		text: "(simple-service '" + name + " " + serviceType +
			" (with-imported-modules '((guix build utils)) #~(begin " + body + ")))",
		comment: spec.Description,
		summary: "添加激活脚本 " + name,
		modules: modules,
	}, nil
}

// simpleDraftGuixMirror 生成 guix-service-type 的 guix-extension：镜像地址与
// 可选的授权公钥。
func (m *Model) simpleDraftGuixMirror(collID string, spec SimpleServiceSpec) (*simpleDraft, error) {
	c, err := m.simpleTarget(collID)
	if err != nil {
		return nil, err
	}
	if err := simpleSystemOnly("镜像源", spec.Layer); err != nil {
		return nil, err
	}
	name, err := simpleName("镜像源", spec.Name)
	if err != nil {
		return nil, err
	}
	if len(spec.MirrorURLs) == 0 {
		return nil, fmt.Errorf("镜像地址为空: %w", errs.ErrValidation)
	}
	urls := make([]string, 0, len(spec.MirrorURLs))
	for _, raw := range spec.MirrorURLs {
		url, err := simpleLine("镜像地址", raw)
		if err != nil {
			return nil, err
		}
		urls = append(urls, simpleQuote(url))
	}
	modules := addSimpleModule(nil, "gnu services", "simple-service")
	modules = addSimpleModule(modules, "gnu services base", "guix-service-type", "guix-extension")
	keys := "'()"
	if key := strings.TrimSpace(spec.PublicKey); key != "" {
		keys = "(list (plain-file " + simpleQuote(name+".pub") + " " + simpleQuote(key) + "))"
		modules = addSimpleModule(modules, "guix gexp", "plain-file")
	}
	return &simpleDraft{
		coll: c,
		text: "(simple-service '" + name + " guix-service-type (guix-extension" +
			" (substitute-urls '(" + strings.Join(urls, " ") + "))" +
			" (authorized-keys " + keys + ")))",
		comment: spec.Description,
		summary: "添加镜像源 " + name,
		modules: modules,
	}, nil
}

// simpleDraftHostsSpecial 生成 hosts 映射条目，或 extra-special-file 特殊文件
// （软链或内嵌文件）条目。
func (m *Model) simpleDraftHostsSpecial(collID string, spec SimpleServiceSpec) (*simpleDraft, error) {
	c, err := m.simpleTarget(collID)
	if err != nil {
		return nil, err
	}
	if err := simpleSystemOnly("主机映射", spec.Layer); err != nil {
		return nil, err
	}
	if spec.SpecialFile {
		return m.simpleDraftSpecialFile(c, spec)
	}
	name, err := simpleName("主机映射", spec.Name)
	if err != nil {
		return nil, err
	}
	ip, err := simpleLine("主机地址", spec.HostIP)
	if err != nil {
		return nil, err
	}
	canonical, err := simpleLine("主机名", spec.HostCanonical)
	if err != nil {
		return nil, err
	}
	modules := addSimpleModule(nil, "gnu services", "simple-service")
	modules = addSimpleModule(modules, "gnu services base", "hosts-service-type", "host")
	host := "(host " + simpleQuote(ip) + " " + simpleQuote(canonical)
	if len(spec.HostAliases) > 0 {
		aliases := make([]string, 0, len(spec.HostAliases))
		for _, raw := range spec.HostAliases {
			alias, err := simpleLine("主机别名", raw)
			if err != nil {
				return nil, err
			}
			aliases = append(aliases, simpleQuote(alias))
		}
		host += " '(" + strings.Join(aliases, " ") + ")"
	}
	host += ")"
	return &simpleDraft{
		coll:    c,
		text:    "(simple-service '" + name + " hosts-service-type (list " + host + "))",
		comment: spec.Description,
		summary: "添加主机 " + canonical,
		modules: modules,
	}, nil
}

// simpleDraftSpecialFile 是 extra-special-file 条目：目标可以是仓库里的文件
// （随创建配套文件一起给出相对 local-file），也可以是一段现成的表达式。
func (m *Model) simpleDraftSpecialFile(c *Collection, spec SimpleServiceSpec) (*simpleDraft, error) {
	dest := strings.TrimSpace(spec.SpecialPath)
	if err := payloadText("特殊文件目标路径", dest); err != nil {
		return nil, err
	}
	if !path.IsAbs(dest) {
		return nil, fmt.Errorf("特殊文件目标路径 %q 必须是绝对路径: %w", dest, errs.ErrValidation)
	}
	target := strings.TrimSpace(spec.SpecialTarget)
	modules := addSimpleModule(nil, "gnu services base", "extra-special-file")
	var files []ScaffoldFile
	var ref string
	if spec.CreateAsset {
		rel, err := simpleRepoPath("特殊文件来源", target)
		if err != nil {
			return nil, err
		}
		local, err := simpleLocalFile(c, rel)
		if err != nil {
			return nil, err
		}
		ref = "(local-file " + simpleQuote(local) + ")"
		files = append(files, ScaffoldFile{Path: rel})
		modules = addSimpleModule(modules, "guix gexp", "local-file")
	} else {
		if err := simpleForm("特殊文件来源", target); err != nil {
			return nil, err
		}
		ref = target
		if binding := simpleGexpBinding(target); binding != "" {
			modules = addSimpleModule(modules, "guix gexp", binding)
		}
	}
	return &simpleDraft{
		coll:    c,
		text:    "(extra-special-file " + simpleQuote(dest) + " " + ref + ")",
		comment: spec.Description,
		summary: "添加特殊文件 " + dest,
		modules: modules,
		files:   files,
	}, nil
}

// simpleGexpBinding 返回目标表达式从 (guix gexp) 引用的内嵌文件构造器符号。
// ensureUseModules 以 bindings 是否齐全判定要不要插导入，所以只有真的用到
// 内嵌文件构造器时才把 (guix gexp) 登记成待补齐模块。
func simpleGexpBinding(text string) string {
	src, err := sexp.Parse([]byte(text))
	if err != nil {
		return ""
	}
	forms := src.Root.Forms()
	if len(forms) != 1 || forms[0].Kind != sexp.List {
		return ""
	}
	head := forms[0].Head()
	if head == "local-file" || inlineFileKinds[head] != "" {
		return head
	}
	return ""
}

// writeSimpleDraft 把渲染结果落到字节上：插入条目、写条目说明、补齐模块，
// 返回变更集与不落盘的配套文件。
func (m *Model) writeSimpleDraft(d *simpleDraft) (SimpleServicePlan, error) {
	if d == nil || d.coll == nil {
		return SimpleServicePlan{}, errs.ErrUnsupportedShape
	}
	c := d.coll
	f := m.Files[c.File]
	if f == nil {
		return SimpleServicePlan{}, fmt.Errorf("%s: %w", c.File, errs.ErrNotFound)
	}
	if err := simpleForm("服务条目", d.text); err != nil {
		return SimpleServicePlan{}, err
	}
	var fragment *sexp.Node
	if d.appendTo != nil {
		cfg := c.ServiceConfig(*d.appendTo)
		if cfg == nil || cfg.Kind != ServicePairs || len(cfg.Fragments) == 0 {
			return SimpleServicePlan{}, fmt.Errorf("%d 号服务条目的配置不是可追加的键值表: %w", *d.appendTo, errs.ErrUnsupportedShape)
		}
		fragment = cfg.Fragments[len(cfg.Fragments)-1]
	}
	updated, err := insertSimpleEntry(f.Data, c, fragment, d.text, d.comment)
	if err != nil {
		return SimpleServicePlan{}, err
	}
	updated, err = ensureSimpleModules(updated, c.Node.Start, d.modules)
	if err != nil {
		return SimpleServicePlan{}, err
	}
	change, err := m.change(c.File, updated, d.summary, c.ID)
	if err != nil {
		return SimpleServicePlan{}, err
	}
	return SimpleServicePlan{
		Changes: []Change{change},
		Files:   d.files,
		Entry:   d.text,
		Modules: simpleModulePaths(d.modules),
	}, nil
}

// insertSimpleEntry 插入条目：fragment 非 nil 时追加到它，否则按集合自己的
// 形状推导插入点（复合值取最后一个可编辑的 (list …) 分片）。
func insertSimpleEntry(src []byte, c *Collection, fragment *sexp.Node, text, comment string) ([]byte, error) {
	var updated []byte
	var err error
	if fragment != nil {
		updated, err = appendElement(src, fragment, text)
	} else {
		updated, err = insertCollectionItem(src, c.Node, text, c.Kind)
	}
	if err != nil {
		return nil, err
	}
	return finishInsertedEntry(src, updated, text, comment)
}

// finishInsertedEntry 整理刚插入的条目：续行按条目的行缩进对齐，comment
// 非空时在条目上方写它的 ";; " 说明行。说明行的规矩与 itemdoc.go 一致：紧贴
// 条目的连续 ";;" 注释行就是该条目的文档。插入段由前后字节的差异界定，再在
// 这一段里找条目本身，所以同一 S-expression 在文件里出现两次也不会认错。
func finishInsertedEntry(before, after []byte, text, comment string) ([]byte, error) {
	at := insertedOffset(before, after)
	added := len(after) - len(before)
	if added <= 0 || at+added > len(after) {
		return nil, fmt.Errorf("插入后找不到条目区间: %w", errs.ErrValidation)
	}
	off := bytes.Index(after[at:at+added], []byte(text))
	if off < 0 {
		return nil, fmt.Errorf("插入段里找不到条目原文: %w", errs.ErrValidation)
	}
	pos := at + off
	if strings.Contains(text, "\n") {
		// 插入只给首行加缩进；多行正文的续行在这里对齐到条目所在行。
		indent := lineIndentAt(after, pos)
		after = sexp.Replace(after, pos, pos+len(text), []byte(strings.ReplaceAll(text, "\n", "\n"+indent)))
	}
	if comment == "" {
		return after, nil
	}
	block := []byte(lineIndentAt(after, pos) + ";; " + comment + "\n")
	return insertDocBefore(after, pos, block), nil
}

// insertedOffset 是 after 相对 before 的第一个差异字节。插入只会让字节变
// 多，所以它就是插入段的起点。
func insertedOffset(before, after []byte) int {
	n := min(len(before), len(after))
	i := 0
	for i < n && before[i] == after[i] {
		i++
	}
	return i
}

// ensureSimpleModules 逐个补齐模块导入。每次插入都在目标位置之前，所以目标
// 偏移按插入长度前移。
func ensureSimpleModules(src []byte, target int, modules []simpleModule) ([]byte, error) {
	updated := src
	for _, mod := range modules {
		parts := strings.Fields(mod.path)
		if len(parts) == 0 {
			continue
		}
		before := len(updated)
		next, err := ensureUseModules(updated, target, parts, mod.bindings)
		if err != nil {
			return nil, err
		}
		target += len(next) - before
		updated = next
	}
	return updated, nil
}

// addSimpleModule 登记一个待补齐的模块；同一路径再次登记时合并 bindings。
func addSimpleModule(modules []simpleModule, path string, bindings ...string) []simpleModule {
	for i := range modules {
		if modules[i].path != path {
			continue
		}
		for _, binding := range bindings {
			if !slices.Contains(modules[i].bindings, binding) {
				modules[i].bindings = append(modules[i].bindings, binding)
			}
		}
		return modules
	}
	return append(modules, simpleModule{path: path, bindings: bindings})
}

func simpleModulePaths(modules []simpleModule) []string {
	if len(modules) == 0 {
		return nil
	}
	out := make([]string, len(modules))
	for i, mod := range modules {
		out[i] = mod.path
	}
	return out
}

// simpleTarget 解析模板的目标集合：必须是一个可编辑的服务集合。
func (m *Model) simpleTarget(collID string) (*Collection, error) {
	id := strings.TrimSpace(collID)
	if id == "" {
		return nil, fmt.Errorf("没有目标集合: %w", errs.ErrValidation)
	}
	c, err := m.editCollection(id)
	if err != nil {
		return nil, err
	}
	if c.Kind != Services {
		return nil, fmt.Errorf("%s 不是服务集合: %w", id, errs.ErrUnsupportedShape)
	}
	if c.Replica != nil || c.Modify != nil {
		return nil, fmt.Errorf("%s 是循环模板或 modify-services 集合，不能直接插入服务条目: %w", id, errs.ErrUnsupportedShape)
	}
	if c.Node == nil {
		return nil, fmt.Errorf("%s 没有可编辑的列表: %w", id, errs.ErrUnsupportedShape)
	}
	return c, nil
}

// envVarsAppendTarget 找可以追加环境变量的已有条目：给了集合 id 时只看它，
// 否则按层探测整个仓库。返回条目字节真正所在的集合与下标。
func (m *Model) envVarsAppendTarget(collID string, layer Layer) (*Collection, int, bool, error) {
	if strings.TrimSpace(collID) != "" {
		c, err := m.simpleTarget(collID)
		if err != nil {
			return nil, 0, false, err
		}
		index, ok := envVarsIndex(c)
		if !ok {
			return nil, 0, false, nil
		}
		owner, index, err := m.ServiceOwner(c.ID, index)
		if err != nil {
			return nil, 0, false, err
		}
		return owner, index, true, nil
	}
	id, index, ok := m.findEnvVarsService(layer)
	if !ok {
		return nil, 0, false, nil
	}
	owner, index, err := m.ServiceOwner(id, index)
	if err != nil {
		return nil, 0, false, err
	}
	return owner, index, true, nil
}

// simpleLayerOf 决定模板落在哪一层：显式给出的层优先，其次是集合的层。
func simpleLayerOf(c *Collection, layer Layer) (Layer, error) {
	if layer == Shared && c != nil {
		layer = c.Layer
	}
	if layer != System && layer != Home {
		return Shared, fmt.Errorf("模板需要系统层或 Home 层: %w", errs.ErrValidation)
	}
	return layer, nil
}

// simpleSystemOnly 拒绝在 Home 层生成系统服务。
func simpleSystemOnly(what string, layer Layer) error {
	if layer == Home {
		return fmt.Errorf("%s 只有系统层服务类型，不能写进 Home: %w", what, errs.ErrValidation)
	}
	return nil
}

// simpleName 校验实例名或符号名。
func simpleName(what, name string) (string, error) {
	name = strings.TrimSpace(name)
	if name == "" {
		return "", fmt.Errorf("%s为空: %w", what, errs.ErrValidation)
	}
	if !validSymbolToken(name) {
		return "", fmt.Errorf("%s %q 不是合法符号: %w", what, name, errs.ErrValidation)
	}
	return name, nil
}

// simpleSymbols 校验一列符号名，去重保序。
func simpleSymbols(what string, names []string) ([]string, error) {
	var out []string
	for _, raw := range names {
		name := strings.TrimSpace(raw)
		if name == "" {
			continue
		}
		if !validSymbolToken(name) {
			return nil, fmt.Errorf("%s %q 不是合法符号: %w", what, name, errs.ErrValidation)
		}
		if !slices.Contains(out, name) {
			out = append(out, name)
		}
	}
	return out, nil
}

// simpleLine 校验落在单行位置的一段必填文本：空值与换行都被拒绝。
func simpleLine(what, value string) (string, error) {
	text := strings.TrimSpace(value)
	if err := payloadText(what, text); err != nil {
		return "", err
	}
	return text, nil
}

// simpleForm 校验一段正文恰好是一个平衡的 Scheme 形式。
func simpleForm(what, text string) error {
	trimmed := strings.TrimSpace(text)
	if trimmed == "" {
		return fmt.Errorf("%s为空: %w", what, errs.ErrValidation)
	}
	src, err := sexp.Parse([]byte(trimmed))
	if err != nil {
		return fmt.Errorf("%s 不是合法的 Scheme 形式: %w", what, errs.ErrValidation)
	}
	forms := src.Root.Forms()
	if len(forms) != 1 {
		return fmt.Errorf("%s 必须是单个 Scheme 形式: %w", what, errs.ErrValidation)
	}
	if _, err := atomValueText(forms[0].Kind, trimmed); err != nil {
		return fmt.Errorf("%s: %w", what, err)
	}
	return nil
}

// simpleTargetPath 校验映射目标：相对路径，不越出根，不含换行。
func simpleTargetPath(what, value string) (string, error) {
	text, err := simpleLine(what, value)
	if err != nil {
		return "", err
	}
	clean := path.Clean(text)
	if strings.HasPrefix(text, "/") || !fs.ValidPath(clean) || clean == "." {
		return "", fmt.Errorf("%s %q 不是合法的相对路径: %w", what, text, errs.ErrValidation)
	}
	return clean, nil
}

// simpleRepoPath 校验并规范化一个仓库相对路径；越出仓库根、绝对路径与空值
// 都拒绝。
func simpleRepoPath(what, value string) (string, error) {
	text, err := simpleLine(what, value)
	if err != nil {
		return "", err
	}
	rel, inside := assetRelPath(nil, ".", filepath.FromSlash(text))
	if !inside {
		return "", fmt.Errorf("%s %q 越出仓库根: %w", what, text, errs.ErrValidation)
	}
	if rel == "." || !fs.ValidPath(rel) {
		return "", fmt.Errorf("%s %q 不是合法的相对路径: %w", what, text, errs.ErrValidation)
	}
	return filepath.ToSlash(rel), nil
}

// simpleLocalFile 把仓库相对路径换成 (local-file …) 的实参：local-file 相对
// 源文件所在目录解析，所以集合在 lib/home/services.scm 时要写 ../../files/。
func simpleLocalFile(c *Collection, rel string) (string, error) {
	local, err := filepath.Rel(filepath.Dir(filepath.FromSlash(c.File)), filepath.FromSlash(rel))
	if err != nil {
		return "", fmt.Errorf("计算 %s 相对 %s 的路径失败: %w", rel, c.File, errs.ErrValidation)
	}
	local = filepath.ToSlash(local)
	if local == "." {
		return "", fmt.Errorf("文件 %s 不能引用它自己: %w", rel, errs.ErrValidation)
	}
	return local, nil
}

// simpleQuote 渲染单行 Scheme 字符串字面量：换行、制表符与回车写成转义
// 序列，条目因此保持一行，读取器解码后仍是同一段文本。sexp.QuoteString
// 只处理引号与反斜线，多行正文会撑破单行条目。
func simpleQuote(text string) string {
	var b strings.Builder
	b.WriteByte('"')
	for i := 0; i < len(text); i++ {
		switch c := text[i]; c {
		case '"', '\\':
			b.WriteByte('\\')
			b.WriteByte(c)
		case '\n':
			b.WriteString(`\n`)
		case '\t':
			b.WriteString(`\t`)
		case '\r':
			b.WriteString(`\r`)
		default:
			b.WriteByte(c)
		}
	}
	b.WriteByte('"')
	return b.String()
}
