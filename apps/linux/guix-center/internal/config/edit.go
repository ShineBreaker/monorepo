// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"bytes"
	"fmt"
	"strconv"
	"strings"
	"unicode"

	"github.com/shinebreaker/guix-center/internal/catalog"
	"github.com/shinebreaker/guix-center/internal/errs"
	"github.com/shinebreaker/guix-center/internal/sexp"
)

func (m *Model) collection(id string) (*Collection, error) {
	i := m.collectionIndex(id)
	if i < 0 {
		return nil, fmt.Errorf("%s: %w", id, errs.ErrNotFound)
	}
	return &m.Collections[i], nil
}

// editCollection resolves a collection for editing: an environment-level
// (packages …)/(services …) view holds no bytes itself, so adds redirect
// to its first inline member; everything else is itself.
func (m *Model) editCollection(id string) (*Collection, error) {
	c, err := m.collection(id)
	if err != nil {
		return nil, err
	}
	if c.Inline || len(c.linked) == 0 {
		return c, nil
	}
	for _, ref := range c.linked {
		member := defineID(ref.file, ref.name)
		if j := m.collectionIndex(member); j >= 0 && m.Collections[j].Inline {
			return &m.Collections[j], nil
		}
	}
	return c, nil
}

func (m *Model) field(id string) (*Field, error) {
	i := m.fieldIndex(id)
	if i < 0 {
		return nil, fmt.Errorf("%s: %w", id, errs.ErrNotFound)
	}
	return &m.Fields[i], nil
}

func (m *Model) toggle(id string) (*Toggle, error) {
	i := m.toggleIndex(id)
	if i < 0 {
		return nil, fmt.Errorf("%s: %w", id, errs.ErrNotFound)
	}
	return &m.Toggles[i], nil
}

func validateEdit(rel string, data []byte) error {
	if strings.HasSuffix(rel, ".scm") {
		if imbalance := sexp.Balance(data); len(imbalance) > 0 {
			first := imbalance[0]
			return fmt.Errorf("%s:%d:%d: %s: %w", rel, first.Line, first.Col, first.Message, errs.ErrValidation)
		}
	}
	if _, err := sexp.Parse(data); err != nil {
		return fmt.Errorf("%s: %w", rel, err)
	}
	return nil
}

func (m *Model) change(rel string, data []byte, summary, source string) (Change, error) {
	if err := validateEdit(rel, data); err != nil {
		return Change{}, err
	}
	change := Change{File: rel, New: data, Summary: summary, Source: source}
	if f := m.Files[rel]; f != nil {
		change.Old = f.Data
	}
	return change, nil
}

func (m *Model) addPackage(collID, spec string) ([]Change, error) {
	if err := validatePackageSpec(spec); err != nil {
		return nil, err
	}
	c, err := m.editCollection(collID)
	if err != nil {
		return nil, err
	}
	if c.Kind != Packages {
		return nil, fmt.Errorf("%s 不是包集合: %w", collID, errs.ErrUnsupportedShape)
	}
	data := m.Files[c.File].Data
	updated, err := insertCollectionItem(data, c.Node, spec, Packages)
	if err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, "添加软件包 "+spec, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// validatePackageSpec checks a Package Spec: a package name with an
// optional @version and an optional :output, such as "emacs",
// "emacs@30.1" or "guile:debug". Spaces, control characters and the
// characters that would break the quoted element are refused, as is an
// empty part around a separator.
func validatePackageSpec(spec string) error {
	if spec == "" {
		return fmt.Errorf("包规格为空: %w", errs.ErrValidation)
	}
	for _, r := range spec {
		if unicode.IsSpace(r) || unicode.IsControl(r) {
			return fmt.Errorf("包规格 %q 含空格或控制字符: %w", spec, errs.ErrValidation)
		}
		switch r {
		case '"', '\'', '`', ';', '(', ')', '\\':
			return fmt.Errorf("包规格 %q 含引号或分隔字符: %w", spec, errs.ErrValidation)
		}
	}
	name, version, hasVersion := strings.Cut(spec, "@")
	if hasVersion && (name == "" || version == "" || strings.Contains(version, "@")) {
		return fmt.Errorf("包规格 %q 的版本写法不对: %w", spec, errs.ErrValidation)
	}
	if base, output, hasOutput := strings.Cut(name, ":"); hasOutput {
		if base == "" || output == "" || strings.Contains(output, ":") {
			return fmt.Errorf("包规格 %q 的输出写法不对: %w", spec, errs.ErrValidation)
		}
	}
	return nil
}

func validSymbolToken(token string) bool {
	if token == "" {
		return false
	}
	for _, r := range token {
		if unicode.IsLetter(r) || unicode.IsDigit(r) {
			continue
		}
		switch r {
		case '-', '_', '.', '+', '@', '%':
			continue
		}
		return false
	}
	return true
}

// packageExpression uses the actual insertion list to choose its Scheme form.
func packageExpression(a compoundAnchor, spec string) (string, error) {
	if a.spec != nil {
		return sexp.QuoteString(spec), nil
	}
	for _, n := range a.items {
		if n.IsList("specification->package") {
			if singleSpecification(n) == nil {
				return "", errs.ErrUnsupportedShape
			}
			if err := validateSingleSpecification(spec); err != nil {
				return "", err
			}
			return "(specification->package " + sexp.QuoteString(spec) + ")", nil
		}
	}
	if (len(a.items) > 0 && a.items[0].Kind == sexp.String) || (len(a.items) == 0 && a.node.Head() != "list") {
		return sexp.QuoteString(spec), nil
	}
	return spec, nil
}

func validateSingleSpecification(spec string) error {
	if strings.Contains(spec, ":") {
		return fmt.Errorf("specification->package 只接受包名和版本: %w", errs.ErrUnsupportedShape)
	}
	return validatePackageSpec(spec)
}

func (m *Model) addString(collID, value string) ([]Change, error) {
	c, err := m.editCollection(collID)
	if err != nil {
		return nil, err
	}
	if c.Replica != nil {
		updated, err := insertCollectionItem(m.Files[c.File].Data, c.Node, sexp.QuoteString(value), c.Kind)
		if err != nil {
			return nil, err
		}
		change, err := m.change(c.File, updated, "添加实例 "+value, c.ID)
		if err != nil {
			return nil, err
		}
		return []Change{change}, nil
	}
	if c.Kind != Strings {
		return nil, fmt.Errorf("%s 不是字符串清单: %w", collID, errs.ErrUnsupportedShape)
	}
	updated, err := insertCollectionItem(m.Files[c.File].Data, c.Node, sexp.QuoteString(value), c.Kind)
	if err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, "添加字符串 "+value, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

func (m *Model) removeItem(collID string, i int) ([]Change, error) {
	c, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	if c.Replica != nil {
		if i < 0 || i >= len(c.Items) {
			return nil, fmt.Errorf("第 %d 项不存在（共 %d 项）: %w", i, len(c.Items), errs.ErrNotFound)
		}
		updated, err := removeNode(m.Files[c.File].Data, c.Node, c.Items[i].Node)
		if err != nil {
			return nil, err
		}
		change, err := m.change(c.File, updated, "移除第 "+strconv.Itoa(i+1)+" 项", c.ID)
		if err != nil {
			return nil, err
		}
		return []Change{change}, nil
	}
	var target *sexp.Node
	count := 0
	switch c.Kind {
	case Packages, Strings:
		count = len(c.Items)
		if i >= 0 && i < count {
			target = c.Items[i].Node
		}
	case Services:
		count = len(c.Services)
		if i >= 0 && i < count {
			target = c.Services[i]
		}
	case Users:
		count = len(c.Items)
		if i >= 0 && i < count {
			target = c.Items[i].Node
		}
	case FileSystems:
		count = len(c.FileSystems)
		if i >= 0 && i < count {
			target = c.FileSystems[i].Node
		}
	default:
		return nil, fmt.Errorf("%s 的集合类型 %s 不支持移除: %w", collID, c.Kind, errs.ErrUnsupportedShape)
	}
	if target == nil {
		return nil, fmt.Errorf("第 %d 项不存在（共 %d 项）: %w", i, count, errs.ErrNotFound)
	}
	if c.foreignNode(target) {
		return nil, fmt.Errorf("第 %d 项来自符号引用的模块集合，请在该 define 里移除: %w", i, errs.ErrUnsupportedShape)
	}
	updated, err := removeCollectionItem(m.Files[c.File].Data, c.Node, target)
	if err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, "移除第 "+strconv.Itoa(i+1)+" 项", c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// serviceExpression renders the (service …) form AddService appends and
// the bindings it names.
func serviceExpression(name string, needsConfig bool) (string, []string, error) {
	return serviceEntryExpression(name, "", needsConfig)
}

// serviceEntryExpression renders one service entry. name is a service type
// (…-service-type) or the catalog's service name; configType is the
// configuration record to write, guessed when "". A helper constructor
// that returns a service (udev-rules-service, extra-special-file) is not a
// service type, so a bare entry for it is refused instead of writing
// "extra-special-file-service-type".
func serviceEntryExpression(name, configType string, needsConfig bool) (string, []string, error) {
	if !validSymbolToken(name) {
		return "", nil, fmt.Errorf("服务名 %q 无效: %w", name, errs.ErrValidation)
	}
	if configType == "" && serviceHelperConstructor(name) {
		return "", nil, fmt.Errorf("%q 不是服务类型，写裸条目得先给出配置记录: %w", name, errs.ErrValidation)
	}
	serviceType := catalog.ServiceType(name)
	bindings := []string{serviceType}
	item := fmt.Sprintf("(service %s)", serviceType)
	if needsConfig {
		if configType == "" {
			configType = catalog.ConfigurationType(name)
			if configType == "" {
				configType = strings.TrimSuffix(serviceType, "-service-type") + "-configuration"
			}
		}
		if !validSymbolToken(configType) {
			return "", nil, fmt.Errorf("配置记录 %q 无效: %w", configType, errs.ErrValidation)
		}
		bindings = append(bindings, configType)
		item = fmt.Sprintf("(service %s (%s))", serviceType, configType)
	}
	return item, bindings, nil
}

// serviceHelperConstructor reports whether name names a procedure that
// returns a service rather than a service type; only a (service …) entry
// cannot express it alone.
func serviceHelperConstructor(name string) bool {
	if strings.HasSuffix(name, "-service-type") {
		return false
	}
	if strings.HasSuffix(name, "-service") {
		return true
	}
	switch name {
	case "extra-special-file", "extra-special-files":
		return true
	}
	return false
}

// addService is AddService: the record type, when one is needed, comes from
// the catalog's naming.
func (m *Model) addService(collID, module, name string, needsConfig bool) ([]Change, error) {
	return m.insertService(collID, module, name, "", needsConfig)
}

// addServiceWithConfigType is addService with the configuration record the
// catalog names, used verbatim instead of a guessed <name>-configuration.
func (m *Model) addServiceWithConfigType(collID, module, name, configType string, needsConfig bool) ([]Change, error) {
	if configType != "" && !validSymbolToken(configType) {
		return nil, fmt.Errorf("配置记录 %q 无效: %w", configType, errs.ErrValidation)
	}
	return m.insertService(collID, module, name, configType, needsConfig)
}

func (m *Model) insertService(collID, module, name, configType string, needsConfig bool) ([]Change, error) {
	c, err := m.editCollection(collID)
	if err != nil {
		return nil, err
	}
	if c.Kind != Services {
		return nil, fmt.Errorf("%s 不是服务集合: %w", collID, errs.ErrUnsupportedShape)
	}
	item, bindings, err := serviceEntryExpression(name, configType, needsConfig)
	if err != nil {
		return nil, err
	}
	data := m.Files[c.File].Data
	updated, err := insertCollectionItem(data, c.Node, item, c.Kind)
	if err != nil {
		return nil, err
	}
	if strings.TrimSpace(module) != "" {
		parts := strings.Fields(module)
		for _, part := range parts {
			if !validSymbolToken(part) {
				return nil, fmt.Errorf("模块名 %q 无效: %w", module, errs.ErrValidation)
			}
		}
		updated, err = ensureUseModules(updated, c.Node.Start, parts, bindings)
		if err != nil {
			return nil, err
		}
	}
	change, err := m.change(c.File, updated, "添加服务 "+name, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

func (m *Model) setToggle(id string, on bool) ([]Change, error) {
	t, err := m.toggle(id)
	if err != nil {
		return nil, err
	}
	if t.On == on {
		return nil, nil
	}
	data := m.Files[t.File].Data
	var updated []byte
	if on {
		updated, err = sexp.Uncomment(data, t.Node.Start, t.Node.End)
	} else {
		updated, err = sexp.CommentOut(data, t.Node)
	}
	if err != nil {
		return nil, err
	}
	summary := "启用 " + t.Title
	if !on {
		summary = "停用 " + t.Title
	}
	change, err := m.change(t.File, updated, summary, t.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

func (m *Model) setField(id, value string) ([]Change, error) {
	f, err := m.field(id)
	if err != nil {
		return nil, err
	}
	if f.Node == nil {
		return nil, fmt.Errorf("%s 没有值节点: %w", id, errs.ErrUnsupportedShape)
	}
	if f.LoopVar {
		return nil, fmt.Errorf("字段 %s 是循环变量，编辑请改实例清单: %w", id, errs.ErrUnsupportedShape)
	}
	// 机器引用的字段是档案键的视图：值写在档案那一处，引用本身不动，
	// 所有消费点（这里、服务、内核参数）随之读到新值。
	if f.Machine != nil {
		return m.setMachineRef(f, value)
	}
	if f.Opaque {
		return nil, fmt.Errorf("字段 %s 的值是仓库外的符号，只读: %w", id, errs.ErrUnsupportedShape)
	}
	if head := compositeHead(f.Node); head != "" {
		return nil, fmt.Errorf("字段 %s 的值是 (%s …) 复合形式，替换会丢掉它引用的变量: %w", id, head, errs.ErrUnsupportedShape)
	}
	text, err := renderFieldValue(f, value)
	if err != nil {
		return nil, err
	}
	data := m.Files[f.File].Data
	updated := sexp.Replace(data, f.Node.Start, f.Node.End, []byte(text))
	if err := validateEdit(f.File, updated); err != nil {
		return nil, err
	}
	if err := verifyFieldRoundTrip(updated, f, text, value); err != nil {
		return nil, err
	}
	change, err := m.change(f.File, updated, "设置 "+f.ID, f.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// setMachineRef writes a machine-ref field's value to the machine archive:
// the field keeps its reference and the archive keeps the value, so one edit
// reaches every consumer of the key. The write keeps the pair's kind, as
// SetPair does, and a list or quoted value is refused whole. A key the
// archive does not hold is ErrNotFound: adding keys is a structural change
// that stays in the source.
func (m *Model) setMachineRef(f *Field, value string) ([]Change, error) {
	ref := f.Machine
	arch := m.machineArchive()
	if arch == nil {
		return nil, fmt.Errorf("仓库没有机器档案，%s 的机器引用无法编辑: %w", f.ID, errs.ErrUnsupportedShape)
	}
	i, ok := machinePairIndex(arch, ref.Key)
	if !ok {
		return nil, fmt.Errorf("机器档案 %s 缺少键 %s，先在档案里补键: %w", arch.File, ref.Key, errs.ErrNotFound)
	}
	switch ref.Kind {
	case "list", "quote":
		return nil, fmt.Errorf("键 %s 的值是列表，替换会丢掉列表结构，请在 %s 里编辑: %w", ref.Key, arch.File, errs.ErrUnsupportedShape)
	}
	return m.setPair(arch.ID, i, "", value)
}

func renderFieldValue(f *Field, value string) (string, error) {
	switch f.Type {
	case Bool:
		on, ok := parseBoolValue(value)
		if !ok {
			return "", fmt.Errorf("%q 不是布尔值: %w", value, errs.ErrValidation)
		}
		if on {
			return "#t", nil
		}
		return "#f", nil
	case Int:
		if _, err := strconv.Atoi(strings.TrimSpace(value)); err != nil {
			return "", fmt.Errorf("%q 不是整数: %w", value, errs.ErrValidation)
		}
		return strings.TrimSpace(value), nil
	case Enum:
		if len(f.Options) > 0 && !containsString(f.Options, value) {
			return "", fmt.Errorf("%q 不在枚举 %v 中: %w", value, f.Options, errs.ErrValidation)
		}
		switch f.Node.Kind {
		case sexp.Quote:
			return "'" + value, nil
		case sexp.Symbol:
			return value, nil
		case sexp.String:
			return sexp.QuoteString(value), nil
		}
		return "'" + value, nil
	case StringList:
		items := splitStringList(value)
		quoted := make([]string, 0, len(items))
		for _, item := range items {
			quoted = append(quoted, sexp.QuoteString(item))
		}
		return "(list " + strings.Join(quoted, " ") + ")", nil
	case SymbolList:
		items := splitStringList(value)
		for _, item := range items {
			if !validSymbolValue(item) {
				return "", fmt.Errorf("%q 不是符号: %w", item, errs.ErrValidation)
			}
		}
		return "(list " + strings.Join(items, " ") + ")", nil
	default:
		// 引号符号是数据不是引用（'us、'host-name）：词法上界面分不出
		// 它与剥了引号的字符串，写入必须以节点形状为准把引号放回去，
		// 否则 'sym 变成 "sym"，Scheme 里符号与字符串是两种类型。
		if f.Node != nil && f.Node.Kind == sexp.Quote && len(f.Node.Children) == 1 &&
			f.Node.Children[0].Kind == sexp.Symbol {
			if !validSymbolValue(value) {
				return "", fmt.Errorf("%q 不是符号: %w", value, errs.ErrValidation)
			}
			return "'" + value, nil
		}
		return sexp.QuoteString(value), nil
	}
}

// validSymbolValue reports whether value can stand as one Scheme symbol
// in a (list …): it must not contain the characters that start another
// form or separate two.
func validSymbolValue(value string) bool {
	if value == "" {
		return false
	}
	for _, r := range value {
		switch r {
		case ' ', '\t', '\r', '\n', '"', '\'', '`', ',', '(', ')', '[', ']', ';', '\\':
			return false
		}
	}
	return true
}

// compositeHeads are the constructors whose value composes a field from
// other variables and lists. Replacing such a value whole would drop the
// variables, so the field is left to source editing.
var compositeHeads = map[string]bool{"append": true, "cons": true, "cons*": true}

// compositeHead is the composite constructor a field value is built with,
// quoted or not, "" when it is none.
func compositeHead(n *sexp.Node) string {
	list := unwrapList(n)
	if list == nil {
		return ""
	}
	head := list.Head()
	if compositeHeads[head] {
		return head
	}
	return ""
}

func splitStringList(value string) []string {
	var out []string
	for _, line := range strings.Split(value, "\n") {
		for _, item := range strings.Split(line, ",") {
			item = strings.TrimSpace(item)
			if item != "" {
				out = append(out, item)
			}
		}
	}
	return out
}

func containsString(values []string, value string) bool {
	for _, v := range values {
		if v == value {
			return true
		}
	}
	return false
}

func parseBoolValue(value string) (bool, bool) {
	switch strings.ToLower(strings.TrimSpace(value)) {
	case "#t", "#true", "true", "1":
		return true, true
	case "#f", "#false", "false", "0":
		return false, true
	}
	return false, false
}

// verifyFieldRoundTrip re-parses the edited file and reads the value back
// from the node that now occupies the replaced byte range. It covers
// direct system fields, service configuration fields and fields the
// descriptor added.
func verifyFieldRoundTrip(data []byte, f *Field, text, want string) error {
	src, err := sexp.Parse(data)
	if err != nil {
		return err
	}
	node := nodeAtSpan(src.Root, f.Node.Start, f.Node.Start+len(text))
	if node == nil {
		return fmt.Errorf("字段 %s 写入后找不到值节点: %w", f.ID, errs.ErrValidation)
	}
	expected, err := normalizedFieldValue(f.Type, want)
	if err != nil {
		return err
	}
	if got := valueText(node, data); got != expected {
		return fmt.Errorf("字段 %s 回读为 %q，期望 %q: %w", f.ID, got, expected, errs.ErrValidation)
	}
	return nil
}

func nodeAtSpan(n *sexp.Node, start, end int) *sexp.Node {
	if n == nil {
		return nil
	}
	if n.Kind != sexp.Whitespace && n.Kind != sexp.Comment && n.Start == start && n.End == end {
		return n
	}
	for _, child := range n.Children {
		if found := nodeAtSpan(child, start, end); found != nil {
			return found
		}
	}
	return nil
}

func normalizedFieldValue(typ ValueType, value string) (string, error) {
	switch typ {
	case Bool:
		on, ok := parseBoolValue(value)
		if !ok {
			return "", fmt.Errorf("%q 不是布尔值: %w", value, errs.ErrValidation)
		}
		if on {
			return "#t", nil
		}
		return "#f", nil
	case Int:
		trimmed := strings.TrimSpace(value)
		if _, err := strconv.Atoi(trimmed); err != nil {
			return "", fmt.Errorf("%q 不是整数: %w", value, errs.ErrValidation)
		}
		return trimmed, nil
	case StringList, SymbolList:
		return strings.Join(splitStringList(value), "\n"), nil
	default:
		return value, nil
	}
}

func (m *Model) setPair(collID string, i int, key, value string) ([]Change, error) {
	c, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	if c.Kind != Alist {
		return nil, fmt.Errorf("%s 不是键值表: %w", collID, errs.ErrUnsupportedShape)
	}
	if i < 0 || i >= len(c.Pairs) {
		return nil, fmt.Errorf("第 %d 项不存在: %w", i, errs.ErrNotFound)
	}
	pair := c.Pairs[i]
	if key == "" {
		key = pair.Key.Value
	}
	if key != pair.Key.Value {
		for j, other := range c.Pairs {
			if j != i && other.Key.Value == key {
				return nil, fmt.Errorf("键 %q 重复: %w", key, errs.ErrValidation)
			}
		}
	}
	data := m.Files[c.File].Data
	// Replace the value first: it is to the right of the key. A value keeps
	// the type of the node it replaces, so a number stays a number and a
	// boolean stays a boolean; a nested list or quoted value is read-only.
	if value != pair.Value.Value {
		text, err := renderPairValue(pair.Value.Node.Kind, value)
		if err != nil {
			return nil, fmt.Errorf("键 %s 的值: %w", key, err)
		}
		data = sexp.Replace(data, pair.Value.Node.Start, pair.Value.Node.End, []byte(text))
	}
	if key != pair.Key.Value {
		text, err := renderPairKey(pair.Key.Node.Kind, key)
		if err != nil {
			return nil, err
		}
		data = sexp.Replace(data, pair.Key.Node.Start, pair.Key.Node.End, []byte(text))
	}
	change, err := m.change(c.File, data, "设置键值 "+key, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// renderPairValue writes value back in the kind the pair's value already
// has: a string stays quoted, a symbol, number or boolean stays a bare
// atom. Switching type and changing a nested list or reference goes
// through the file editor, so those are ErrUnsupportedShape.
func renderPairValue(kind sexp.Kind, value string) (string, error) {
	switch kind {
	case sexp.String:
		return sexp.QuoteString(value), nil
	case sexp.Symbol, sexp.Number, sexp.Bool:
		return atomValueText(kind, value)
	}
	return "", fmt.Errorf("%s值只读，改类型或引用请到源码编辑: %w", kindLabel(kind), errs.ErrUnsupportedShape)
}

// renderPairKey writes a key back in the kind it already has.
func renderPairKey(kind sexp.Kind, key string) (string, error) {
	switch kind {
	case sexp.String:
		return sexp.QuoteString(key), nil
	case sexp.Symbol:
		return atomValueText(sexp.Symbol, key)
	}
	return "", fmt.Errorf("键 %s 不能编辑: %w", kindLabel(kind), errs.ErrUnsupportedShape)
}

// atomValueText checks that value is exactly one atom of kind and returns
// it as source text.
func atomValueText(kind sexp.Kind, value string) (string, error) {
	text := strings.TrimSpace(value)
	if text == "" {
		return "", fmt.Errorf("值为空: %w", errs.ErrValidation)
	}
	src, err := sexp.Parse([]byte(text))
	if err != nil {
		return "", fmt.Errorf("%q 不是合法的 Scheme 形式: %w", value, errs.ErrValidation)
	}
	forms := src.Root.Forms()
	if len(forms) != 1 || forms[0].Start != 0 || forms[0].End != len(text) {
		return "", fmt.Errorf("%q 不是单个 Scheme 值: %w", value, errs.ErrValidation)
	}
	if forms[0].Kind != kind {
		return "", fmt.Errorf("%q 不是%s: %w", value, kindLabel(kind), errs.ErrValidation)
	}
	return text, nil
}

// kindLabel names a node kind for the interface's error sentences.
func kindLabel(kind sexp.Kind) string {
	switch kind {
	case sexp.String:
		return "字符串"
	case sexp.Symbol:
		return "符号"
	case sexp.Number:
		return "数字"
	case sexp.Bool:
		return "布尔"
	case sexp.List:
		return "列表"
	case sexp.Quote:
		return "引用"
	}
	return "表达式"
}

func (m *Model) addPair(collID, key, value string) ([]Change, error) {
	c, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	if c.Kind != Alist {
		return nil, fmt.Errorf("%s 不是键值表: %w", collID, errs.ErrUnsupportedShape)
	}
	if key == "" {
		return nil, fmt.Errorf("键为空: %w", errs.ErrValidation)
	}
	for _, pair := range c.Pairs {
		if pair.Key.Value == key {
			return nil, fmt.Errorf("键 %q 重复: %w", key, errs.ErrValidation)
		}
	}
	item := "(" + sexp.QuoteString(key) + " . " + sexp.QuoteString(value) + ")"
	updated, err := appendElement(m.Files[c.File].Data, c.Node, item)
	if err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, "添加键值 "+key, c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

func (m *Model) addChannel(snippet string) ([]Change, error) {
	if m.Repo.Channels == "" {
		return nil, fmt.Errorf("没有频道文件: %w", errs.ErrNotFound)
	}
	f := m.Files[m.Repo.Channels]
	if f == nil || f.Src == nil {
		return nil, fmt.Errorf("%s: %w", m.Repo.Channels, errs.ErrNotFound)
	}
	form := parseSingleForm(snippet)
	if form == nil || form.Head() != "channel" {
		return nil, fmt.Errorf("频道片段必须是单个 (channel …): %w", errs.ErrValidation)
	}
	list := findChannelInsertionList(f.Src.Root)
	if list == nil {
		return nil, fmt.Errorf("%s 里没有频道列表: %w", m.Repo.Channels, errs.ErrUnsupportedShape)
	}
	updated, err := appendElement(f.Data, list, strings.TrimSpace(snippet))
	if err != nil {
		return nil, err
	}
	change, err := m.change(m.Repo.Channels, updated, "添加频道", m.Repo.Channels+"#channels")
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

func findChannelInsertionList(n *sexp.Node) *sexp.Node {
	if n == nil {
		return nil
	}
	if n.Kind == sexp.File {
		for _, form := range n.Forms() {
			if found := findChannelInsertionList(form); found != nil {
				return found
			}
		}
		return nil
	}
	if found := findChannelList(n); found != nil {
		return found
	}
	list := unwrapList(n)
	if list == nil {
		return nil
	}
	data := dataNodes(list)
	head := list.Head()
	if len(data) == 0 && head != "" && head != "append" && head != "cons*" {
		return list
	}
	for _, item := range data {
		if found := findChannelInsertionList(item); found != nil {
			return found
		}
	}
	return nil
}

func (m *Model) hasChannel(name string) bool {
	return m.channelIndex(name) >= 0
}

// removeChannel deletes the (channel …) declaration of name from the
// channels file: a minimal byte removal, not a re-serialization.
func (m *Model) removeChannel(name string) ([]Change, error) {
	if m.Repo.Channels == "" {
		return nil, fmt.Errorf("没有频道文件: %w", errs.ErrNotFound)
	}
	if strings.TrimSpace(name) == "" {
		return nil, fmt.Errorf("频道名为空: %w", errs.ErrValidation)
	}
	f := m.Files[m.Repo.Channels]
	if f == nil || f.Src == nil {
		return nil, fmt.Errorf("%s: %w", m.Repo.Channels, errs.ErrNotFound)
	}
	list := findChannelList(f.Src.Root)
	if list == nil {
		return nil, fmt.Errorf("%s 里没有频道列表: %w", m.Repo.Channels, errs.ErrUnsupportedShape)
	}
	var target *sexp.Node
	for _, item := range dataNodes(list) {
		if isChannelForm(item) && channelName(item) == name {
			target = item
			break
		}
	}
	if target == nil {
		return nil, fmt.Errorf("频道 %s 不在 %s: %w", name, m.Repo.Channels, errs.ErrNotFound)
	}
	updated, err := removeCollectionItem(f.Data, list, target)
	if err != nil {
		return nil, err
	}
	change, err := m.change(m.Repo.Channels, updated, "移除频道 "+name, m.Repo.Channels+"#channels")
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// appendElement adds item before the list's closing parenthesis. It
// treats the first symbol as a constructor head (list, append, cons*),
// unlike sexp.AppendItem which only knows list.
func appendElement(src []byte, list *sexp.Node, item string) ([]byte, error) {
	if list == nil || list.Kind != sexp.List {
		return nil, fmt.Errorf("节点不是列表: %w", errs.ErrUnsupportedShape)
	}
	if list.Open < 0 || list.Close <= list.Open || list.Close >= len(src) {
		return nil, fmt.Errorf("列表区间无效: %w", errs.ErrValidation)
	}
	data := dataNodes(list)
	if len(data) == 0 {
		forms := list.Forms()
		pos := list.Open + 1
		constructor := false
		if len(forms) > 0 && forms[0].Kind == sexp.Symbol && constructorHeads[forms[0].Text] {
			pos = forms[0].End
			constructor = true
		}
		if bytes.IndexByte(src[list.Open:list.Close], '\n') >= 0 {
			indent := lineIndentAt(src, list.Start) + "  "
			for _, child := range list.Children {
				if child.Kind == sexp.Comment {
					indent = lineIndentAt(src, child.Start)
					break
				}
			}
			closeLine := bytes.LastIndexByte(src[:list.Close], '\n') + 1
			if closeLine > 0 && allBlankBytes(src[closeLine:list.Close]) && closeLine < list.Close {
				indent = string(src[closeLine:list.Close])
			}
			if closeLine > 0 && allBlankBytes(src[closeLine:list.Close]) {
				return sexp.Insert(src, closeLine, []byte(indent+item+"\n")), nil
			}
			return sexp.Insert(src, list.Close, []byte("\n"+indent+item)), nil
		}
		if constructor {
			return sexp.Insert(src, pos, []byte(" "+item)), nil
		}
		// An empty quoted list has no head to separate the item from.
		return sexp.Insert(src, pos, []byte(item)), nil
	}
	last := data[len(data)-1]
	if last.Start < list.Open || last.End > list.Close {
		return nil, fmt.Errorf("列表元素区间无效: %w", errs.ErrValidation)
	}
	multiline := bytes.IndexByte(src[list.Open:list.Close], '\n') >= 0
	if !multiline {
		return sexp.Insert(src, last.End, []byte(" "+item)), nil
	}
	indent := lineIndentAt(src, last.Start)
	closeLine := bytes.LastIndexByte(src[:list.Close], '\n') + 1
	if !allBlankBytes(src[lineStartAt(src, last.Start):last.Start]) {
		if closeLine > 0 && allBlankBytes(src[closeLine:list.Close]) {
			indent = string(src[closeLine:list.Close])
		} else {
			indent = strings.Repeat(" ", columnAt(src, data[0].Start))
		}
	}
	if closeLine > 0 && allBlankBytes(src[closeLine:list.Close]) {
		return sexp.Insert(src, closeLine, []byte(indent+item+"\n")), nil
	}
	return sexp.Insert(src, list.Close, []byte("\n"+indent+item)), nil
}

func removeNode(src []byte, list, target *sexp.Node) ([]byte, error) {
	if list == nil || list.Kind != sexp.List {
		return nil, fmt.Errorf("节点不是列表: %w", errs.ErrUnsupportedShape)
	}
	data := dataNodes(list)
	i := -1
	for j, node := range data {
		if node == target {
			i = j
			break
		}
	}
	if i < 0 {
		return nil, fmt.Errorf("要移除的项不是集合的直接元素: %w", errs.ErrUnsupportedShape)
	}
	if len(data) == 1 {
		return sexp.Remove(src, dataStart(list), list.Close), nil
	}
	if i < len(data)-1 {
		return sexp.Remove(src, data[i].Start, data[i+1].Start), nil
	}
	return sexp.Remove(src, data[i-1].End, data[i].End), nil
}

func dataStart(list *sexp.Node) int {
	forms := list.Forms()
	if len(forms) > 0 && forms[0].Kind == sexp.Symbol && constructorHeads[forms[0].Text] {
		return forms[0].End
	}
	return list.Open + 1
}

func lineStartAt(src []byte, off int) int {
	if off > len(src) {
		off = len(src)
	}
	for off > 0 && src[off-1] != '\n' {
		off--
	}
	return off
}

func lineIndentAt(src []byte, off int) string {
	start := lineStartAt(src, off)
	i := start
	for i < off && (src[i] == ' ' || src[i] == '\t') {
		i++
	}
	return string(src[start:i])
}

func columnAt(src []byte, off int) int {
	return off - lineStartAt(src, off)
}

// addFileSystem 向 file-systems 集合插入最小骨架记录：device 与
// mount-point 是占位的空字符串，用户在行内编辑器里改成真值。ext4 是
// 最常见的根文件系统类型，作为默认比空类型可读。
func (m *Model) addFileSystem(collID string) ([]Change, error) {
	c, err := m.editCollection(collID)
	if err != nil {
		return nil, err
	}
	if c.Kind != FileSystems {
		return nil, fmt.Errorf("%s 不是 file-systems 集合: %w", collID, errs.ErrUnsupportedShape)
	}
	item := `(file-system (device "") (mount-point "") (type "ext4"))`
	data := m.Files[c.File].Data
	updated, err := insertCollectionItem(data, c.Node, item, c.Kind)
	if err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, "添加文件系统记录", c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// collectionSetItem rewrites the bytes of item i of a string or package
// collection. text is one complete Scheme form: it passes the same
// balanced-form validation as the append editor's item edits. A string
// item is rewritten as a string (the bare text is quoted again), a symbol
// item as its literal text, so a miscategorized edit cannot smuggle a
// second form past the round-trip check. A foreign item (bytes live in a
// module define the collection only references) is not edited here: the
// change belongs to that define's collection.
func (m *Model) collectionSetItem(collID string, i int, text string) ([]Change, error) {
	c, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	if c.Kind != Strings && c.Kind != Packages {
		return nil, fmt.Errorf("%s 的集合类型 %s 不支持条目改写: %w", collID, c.Kind, errs.ErrUnsupportedShape)
	}
	if i < 0 || i >= len(c.Items) {
		return nil, fmt.Errorf("第 %d 项不存在（共 %d 项）: %w", i, len(c.Items), errs.ErrNotFound)
	}
	item := c.Items[i]
	if item.Node == nil {
		return nil, fmt.Errorf("第 %d 项没有可定位的字节: %w", i, errs.ErrUnsupportedShape)
	}
	if c.foreignNode(item.Node) {
		return nil, fmt.Errorf("第 %d 项来自符号引用的模块集合，请在该 define 里编辑: %w", i, errs.ErrUnsupportedShape)
	}
	text = strings.TrimSpace(text)
	if text == "" {
		return nil, fmt.Errorf("条目不空: %w", errs.ErrUnsupportedShape)
	}
	var form string
	target := item.Node
	if arg := singleSpecification(target); arg != nil {
		if err := validateSingleSpecification(text); err != nil {
			return nil, err
		}
		target = arg
	}
	if target.Kind == sexp.String {
		form = sexp.QuoteString(text)
	} else {
		if err := validateSingleForm(text); err != nil {
			return nil, err
		}
		form = text
	}
	data := m.Files[c.File].Data
	if nodeText, ok := itemText(data, target); ok && nodeText == form {
		return nil, nil
	}
	updated := sexp.Replace(data, target.Start, target.End, []byte(form))
	// 复核：重新解析后同一位置必须仍是这一项，且文本正是写入的内容。
	if err := validateEdit(c.File, updated); err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, "改写第 "+strconv.Itoa(i+1)+" 项", c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// collectionMoveItem moves item i of a string or package collection to
// position to inside its own list. Only items that share one parent list
// can be reordered: cross-list moves cross group boundaries and assembly
// arguments, where order is load-bearing, so they fail closed.
func (m *Model) collectionMoveItem(collID string, i, to int) ([]Change, error) {
	c, err := m.collection(collID)
	if err != nil {
		return nil, err
	}
	if c.Kind != Strings && c.Kind != Packages {
		return nil, fmt.Errorf("%s 的集合类型 %s 不支持条目排序: %w", collID, c.Kind, errs.ErrUnsupportedShape)
	}
	if i < 0 || i >= len(c.Items) {
		return nil, fmt.Errorf("第 %d 项不存在（共 %d 项）: %w", i, len(c.Items), errs.ErrNotFound)
	}
	if to < 0 {
		to = 0
	}
	if to >= len(c.Items) {
		to = len(c.Items) - 1
	}
	if to == i {
		return nil, nil
	}
	item := c.Items[i]
	if item.Node == nil {
		return nil, fmt.Errorf("第 %d 项没有可定位的字节: %w", i, errs.ErrUnsupportedShape)
	}
	if c.foreignNode(item.Node) {
		return nil, fmt.Errorf("第 %d 项来自符号引用的模块集合，请在该 define 里排序: %w", i, errs.ErrUnsupportedShape)
	}
	data := m.Files[c.File].Data
	parent := parentListOf(c.Node, item.Node)
	if parent == nil {
		return nil, fmt.Errorf("第 %d 项找不到所在的清单: %w", i, errs.ErrUnsupportedShape)
	}
	targetItem := c.Items[to]
	if targetItem.Node == nil || parentListOf(c.Node, targetItem.Node) != parent {
		return nil, fmt.Errorf("第 %d 项与第 %d 项不在同一份清单里，不能交换顺序: %w", i, to, errs.ErrUnsupportedShape)
	}
	siblings := dataNodes(parent)
	fromIdx, toIdx := -1, -1
	for idx, sib := range siblings {
		if sib.Start == item.Node.Start && sib.End == item.Node.End {
			fromIdx = idx
		}
		if sib.Start == targetItem.Node.Start && sib.End == targetItem.Node.End {
			toIdx = idx
		}
	}
	if fromIdx < 0 || toIdx < 0 {
		return nil, fmt.Errorf("第 %d 项不在所在清单的数据序列里: %w", i, errs.ErrUnsupportedShape)
	}
	updated, err := moveListItem(data, parent, fromIdx, toIdx)
	if err != nil {
		return nil, err
	}
	if err := validateEdit(c.File, updated); err != nil {
		return nil, err
	}
	change, err := m.change(c.File, updated, "调整第 "+strconv.Itoa(i+1)+" 项的顺序", c.ID)
	if err != nil {
		return nil, err
	}
	return []Change{change}, nil
}

// parentListOf 在 root 的子树里找直接包含 target 的清单节点。
// 节点没有父指针，按字节范围递归：target 严格落在某个 List 孩子的
// 括号内时，那个孩子就是候选，再向里找更紧的一层。
func parentListOf(root, target *sexp.Node) *sexp.Node {
	if root == nil || target == nil {
		return nil
	}
	var best *sexp.Node
	var walk func(n *sexp.Node)
	walk = func(n *sexp.Node) {
		if n.Kind != sexp.List {
			// Quote 也要穿：元素常在 '(…) 或 #~(…) 之下
			if n.Kind != sexp.Quote {
				return
			}
		}
		if target.Start < n.Start || target.End > n.End {
			return
		}
		if n.Kind == sexp.List && target.Start >= n.Start && target.End <= n.End && n != target {
			best = n
		}
		for _, child := range n.Children {
			if child.Kind == sexp.List || child.Kind == sexp.Quote {
				if target.Start >= child.Start && target.End <= child.End && child != target {
					walk(child)
				}
			}
		}
	}
	walk(root)
	return best
}

// validateSingleForm 要求文本恰好是一个平衡的 Scheme 形式：剥了首尾
// 空白后，解析出的唯一形式必须覆盖全部内容。
func validateSingleForm(text string) error {
	parsed, err := sexp.Parse([]byte(text))
	if err != nil {
		return fmt.Errorf("不是合法的 Scheme 形式: %w", err)
	}
	forms := parsed.Root.Forms()
	if len(forms) != 1 {
		return fmt.Errorf("必须恰好是一个 Scheme 形式，现在是 %d 个: %w", len(forms), errs.ErrUnsupportedShape)
	}
	if string(text[forms[0].Start:forms[0].End]) != strings.TrimSpace(text) {
		return fmt.Errorf("形式之外还有多余文本: %w", errs.ErrUnsupportedShape)
	}
	return nil
}

// itemText 读取节点覆盖的原文。
func itemText(data []byte, n *sexp.Node) (string, bool) {
	if n == nil || n.Start < 0 || n.End > len(data) || n.Start >= n.End {
		return "", false
	}
	return string(data[n.Start:n.End]), true
}

// moveListItem 把清单里第 from 个数据元素移动到第 to 个位置（删除后
// 序列的序号）。元素独占一行时按行搬移并沿用目标行的缩进；与相邻
// 元素同行时行内加空格插入。其余字节一律不动。
func moveListItem(data []byte, list *sexp.Node, from, to int) ([]byte, error) {
	items := dataNodes(list)
	if from < 0 || from >= len(items) || to < 0 {
		return nil, fmt.Errorf("清单只有 %d 项: %w", len(items), errs.ErrNotFound)
	}
	if to >= len(items) {
		to = len(items) - 1
	}
	if from == to {
		return data, nil
	}
	target := items[from]
	text := strings.TrimSpace(string(data[target.Start:target.End]))
	removed, err := removeNode(data, list, target)
	if err != nil {
		return nil, err
	}
	// 重新解析定位删除后的清单与元素。
	src2, err := sexp.Parse(removed)
	if err != nil {
		return nil, err
	}
	node := nodeStartingAt(src2.Root, list.Start)
	if node == nil {
		return nil, fmt.Errorf("删除后找不到清单节点: %w", errs.ErrValidation)
	}
	remaining := dataNodes(node)
	switch {
	case len(remaining) == 0:
		return appendElement(removed, node, text)
	case to < len(remaining):
		anchor := remaining[to]
		lineStart := lineStartAt(removed, anchor.Start)
		if strings.TrimRight(string(removed[lineStart:anchor.Start]), " \t") == "" {
			indent := lineIndentAt(removed, anchor.Start)
			return sexp.Insert(removed, lineStart, []byte(indent+text+"\n")), nil
		}
		return sexp.Insert(removed, anchor.Start, []byte(text+" ")), nil
	default:
		return appendElement(removed, node, text)
	}
}
