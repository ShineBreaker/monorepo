// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package channeldb

import (
	"strings"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

var controlForms = map[string]bool{
	"inherit":                   true,
	"default":                   true,
	"default*":                  true,
	"thunked":                   true,
	"delayed":                   true,
	"innate":                    true,
	"sanitize":                  true,
	"location":                  true,
	"fields":                    true,
	"protocol":                  true,
	"constructor":               true,
	"predicate":                 true,
	"serialize":                 true,
	"serializer":                true,
	"prefix":                    true,
	"no-serialization":          true,
	"list":                      true,
	"list*":                     true,
	"cons":                      true,
	"cons*":                     true,
	"append":                    true,
	"apply":                     true,
	"map":                       true,
	"filter":                    true,
	"remove":                    true,
	"delete":                    true,
	"alist-delete":              true,
	"prepend":                   true,
	"replace":                   true,
	"modify-inputs":             true,
	"inputs":                    true,
	"propagated-inputs":         true,
	"native-inputs":             true,
	"cargo-inputs":              true,
	"cargo-native-inputs":       true,
	"cargo-development-inputs":  true,
	"go-inputs":                 true,
	"go-native-inputs":          true,
	"package-inputs":            true,
	"package-native-input":      true,
	"package-propagated-inputs": true,
	"if":                        true,
	"when":                      true,
	"unless":                    true,
	"let":                       true,
	"let*":                      true,
	"lambda":                    true,
	"quote":                     true,
	"quasiquote":                true,
	"unquote":                   true,
	"unquote-splicing":          true,
	"string-append":             true,
}

func extractFile(src *sexp.Source, rel, module string) (packages []Package, services []Service, skipped int) {
	forms := src.Root.Forms()
	exported := exportedSymbols(forms)
	var extensions []extensionService
	for _, form := range forms {
		switch form.Head() {
		case "define-module":
			continue
		case "define-public":
			pkg, isPackage, bad := packageOf(src, form, rel, module)
			if !isPackage {
				if svc, isService, serviceBad := serviceOf(src, form, module); isService {
					if serviceBad {
						skipped++
					} else {
						services = append(services, svc)
					}
				}
			} else {
				if pkg.Name == "" {
					skipped++
				} else {
					if bad {
						skipped++
					}
					packages = append(packages, pkg)
				}
			}
			if name, desc, ok := serviceTypeOf(form, exported, true); ok {
				extensions = append(extensions, extensionService{name: name, description: desc})
			}
		case "define":
			if name, desc, ok := serviceTypeOf(form, exported, false); ok {
				extensions = append(extensions, extensionService{name: name, description: desc})
			}
		case "define-record-type*", "define-configuration", "define-configuration/no-serialization":
			svc, ok, bad := serviceOf(src, form, module)
			if !ok {
				continue
			}
			if bad {
				skipped++
				continue
			}
			services = append(services, svc)
		}
	}
	return packages, mergeExtensionServices(services, extensions, module), skipped
}

// extensionService is one *-service-type definition collected before it is
// merged with the record-backed services of the same file.
type extensionService struct {
	name        string
	description string
}

// exportedSymbols collects the #:export and #:re-export names of the file's
// define-module. Plain symbols and (rename old new) specs are understood;
// anything else contributes its symbol forms.
func exportedSymbols(forms []*sexp.Node) map[string]bool {
	out := map[string]bool{}
	for _, form := range forms {
		if form.Head() != "define-module" {
			continue
		}
		options := form.Forms()
		for i, option := range options {
			if option.Kind != sexp.Symbol {
				continue
			}
			switch option.Text {
			case "#:export", "#:re-export":
				if i+1 < len(options) {
					for _, item := range options[i+1].Forms() {
						addExported(out, item)
					}
				}
			}
		}
	}
	return out
}

func addExported(out map[string]bool, item *sexp.Node) {
	switch item.Kind {
	case sexp.Symbol:
		out[item.Text] = true
	case sexp.List:
		forms := item.Forms()
		if len(forms) >= 3 && forms[0].Kind == sexp.Symbol && forms[0].Text == "rename" && forms[2].Kind == sexp.Symbol {
			out[forms[2].Text] = true
			return
		}
		for _, form := range forms {
			if form.Kind == sexp.Symbol {
				out[form.Text] = true
			}
		}
	}
}

// serviceTypeOf reads (define-public NAME VAL) or (define NAME VAL) when VAL is
// a (service-type ...) form. A private define is only read when NAME is
// exported. Shapes that are not service types are ignored without counting
// as skipped.
func serviceTypeOf(form *sexp.Node, exported map[string]bool, public bool) (name, description string, ok bool) {
	forms := form.Forms()
	if len(forms) != 3 || forms[1].Kind != sexp.Symbol {
		return "", "", false
	}
	name = forms[1].Text
	if !strings.HasSuffix(name, "-service-type") {
		return "", "", false
	}
	if !public && !exported[name] {
		return "", "", false
	}
	node := serviceTypeForm(forms[2])
	if node == nil {
		return "", "", false
	}
	return name, serviceTypeDescription(node), true
}

// serviceTypeForm strips the outer let/let* bindings that some service types
// use to precompute their extensions.
func serviceTypeForm(node *sexp.Node) *sexp.Node {
	switch node.Head() {
	case "service-type":
		return node
	case "let", "let*", "letrec", "letrec*":
		forms := node.Forms()
		if len(forms) < 3 {
			return nil
		}
		for _, body := range forms[2:] {
			if found := serviceTypeForm(body); found != nil {
				return found
			}
		}
	}
	return nil
}

func serviceTypeDescription(node *sexp.Node) string {
	desc := field(node, "description")
	if desc == nil {
		return ""
	}
	forms := desc.Forms()
	if len(forms) < 2 || forms[1].Kind != sexp.String {
		return ""
	}
	value, ok := forms[1].Value()
	if !ok {
		return ""
	}
	return strings.TrimSpace(value)
}

// mergeExtensionServices adds extension-only service types and fills the
// description of a record-backed service of the same name, so one service
// keeps one entry.
func mergeExtensionServices(services []Service, extensions []extensionService, module string) []Service {
	for _, ext := range extensions {
		base := strings.TrimSuffix(ext.name, "-service-type")
		merged := false
		for i := range services {
			if services[i].Name != base {
				continue
			}
			merged = true
			if services[i].Description == "" {
				services[i].Description = ext.description
			}
			break
		}
		if !merged {
			services = append(services, Service{
				Name:        base,
				Module:      module,
				Description: ext.description,
				Extension:   true,
			})
		}
	}
	return services
}

func packageOf(src *sexp.Source, form *sexp.Node, rel, module string) (Package, bool, bool) {
	forms := form.Forms()
	if len(forms) < 3 {
		return Package{}, false, false
	}
	pkgForm := packageForm(forms[2:])
	if pkgForm == nil {
		return Package{}, false, false
	}
	if forms[1].Kind == sexp.List {
		if _, _, ok := packageHeader(forms[1]); !ok {
			return Package{}, false, false
		}
	}

	pkg := Package{Module: module, Location: rel}
	headerName, headerVersion, headerOK := packageHeader(forms[1])
	if headerOK {
		pkg.Name = headerName
		pkg.Version = headerVersion
	}

	bad := false
	name, nameOK, namePresent := fieldString(pkgForm, "name")
	if namePresent {
		if nameOK && name != "" {
			pkg.Name = name
		} else {
			bad = true
		}
	}
	if pkg.Name == "" {
		bad = true
		return pkg, true, bad
	}

	if version, ok, present := fieldString(pkgForm, "version"); present {
		if ok {
			pkg.Version = version
		} else {
			bad = true
		}
	}
	pkg.Synopsis, bad = optionalString(pkgForm, "synopsis", bad)
	pkg.Description, bad = optionalString(pkgForm, "description", bad)
	pkg.HomePage, bad = optionalString(pkgForm, "home-page", bad)

	if node := field(pkgForm, "license"); node != nil {
		pkg.License = licenseText(src, node)
		if pkg.License == "" {
			bad = true
		}
	}
	if node := field(pkgForm, "build-system"); node != nil {
		if atoms := atomTexts(node, "build-system"); len(atoms) > 0 {
			pkg.BuildSystem = atoms[0]
		} else {
			bad = true
		}
	}
	pkg.Inputs = inputNames(src, pkgForm)
	for _, head := range []string{"inputs", "propagated-inputs"} {
		if node := field(pkgForm, head); node != nil && len(inputNamesOf(node)) == 0 && !emptyInputs(node) {
			bad = true
		}
	}
	return pkg, true, bad
}

func serviceOf(src *sexp.Source, form *sexp.Node, module string) (Service, bool, bool) {
	forms := form.Forms()
	if len(forms) < 2 {
		return Service{}, false, false
	}
	name := ""
	switch form.Head() {
	case "define-record-type*":
		name = forms[1].Text
	case "define-configuration", "define-configuration/no-serialization":
		if forms[1].Kind != sexp.Symbol {
			return Service{}, true, true
		}
		name = forms[1].Text
	case "define-public":
		if len(forms) < 3 {
			return Service{}, false, false
		}
		if forms[1].Kind != sexp.Symbol {
			return Service{}, false, false
		}
		node := forms[2]
		if node.Head() == "define-record-type*" {
			if len(node.Forms()) < 2 {
				return Service{}, true, true
			}
			name = node.Forms()[1].Text
			form = node
			forms = node.Forms()
		} else if node.Head() == "define-configuration" || node.Head() == "define-configuration/no-serialization" {
			if len(node.Forms()) < 2 {
				return Service{}, true, true
			}
			name = node.Forms()[1].Text
			form = node
			forms = node.Forms()
		} else {
			return Service{}, false, false
		}
	default:
		return Service{}, false, false
	}

	name = strings.TrimPrefix(name, "<")
	name = strings.TrimSuffix(name, ">")
	if !strings.HasSuffix(name, "-configuration") {
		return Service{}, false, false
	}

	svc := Service{
		Name:       strings.TrimSuffix(name, "-configuration"),
		ConfigType: name,
		Module:     module,
	}
	var fields []*sexp.Node
	switch form.Head() {
	case "define-record-type*":
		if len(forms) > 2 {
			fields = forms[2:]
		}
		for _, candidate := range fields {
			if candidate.Kind != sexp.List {
				continue
			}
			field, ok := recordTypeField(src, candidate)
			if !ok {
				if isControl(candidate) {
					continue
				}
				return Service{}, true, true
			}
			svc.Fields = append(svc.Fields, field)
		}
	case "define-configuration", "define-configuration/no-serialization":
		if len(forms) > 2 {
			fields = forms[2:]
		}
		for _, candidate := range fields {
			field, ok := configurationField(src, candidate)
			if !ok {
				if isControl(candidate) {
					continue
				}
				return Service{}, true, true
			}
			svc.Fields = append(svc.Fields, field)
		}
	}
	return svc, true, false
}

// packageForm 找值位置上的 (package …)；包定义常用 let 包裹计算局部
// 变量（图标路径、补丁列表），体末尾才是包表格，let*、letrec 同理会
// 出现。剥壳递归走下去，找不到就是形状不认识。
func packageForm(forms []*sexp.Node) *sexp.Node {
	for _, form := range forms {
		switch form.Head() {
		case "package", "package/inherit":
			return form
		case "let", "let*", "letrec", "letrec*":
			if inner := packageForm(form.Forms()[1:]); inner != nil {
				return inner
			}
		}
	}
	return nil
}

func packageHeader(node *sexp.Node) (name, version string, ok bool) {
	if node == nil {
		return "", "", false
	}
	if node.Kind == sexp.Symbol {
		return node.Text, "", true
	}
	if node.Kind != sexp.List {
		return "", "", false
	}
	forms := node.Forms()
	if len(forms) < 2 || forms[0].Kind != sexp.Symbol {
		return "", "", false
	}
	switch forms[1].Kind {
	case sexp.String:
		value, _ := forms[1].Value()
		return forms[0].Text, value, true
	case sexp.Number:
		return forms[0].Text, forms[1].Text, true
	default:
		return "", "", false
	}
}

func recordTypeField(src *sexp.Source, node *sexp.Node) (ServiceField, bool) {
	forms := node.Forms()
	if len(forms) < 2 || forms[0].Kind != sexp.Symbol {
		return ServiceField{}, false
	}
	field := ServiceField{Name: forms[0].Text}
	for _, option := range forms[2:] {
		if option.Head() != "default" && option.Head() != "default*" {
			continue
		}
		values := option.Forms()
		if len(values) < 2 {
			return ServiceField{}, false
		}
		field.HasDefault = true
		field.Default = rawText(src, values[1])
		field.Opaque = values[1].Kind == sexp.Symbol
		break
	}
	return field, true
}

func configurationField(src *sexp.Source, node *sexp.Node) (ServiceField, bool) {
	forms := node.Forms()
	if len(forms) < 2 || forms[0].Kind != sexp.Symbol {
		return ServiceField{}, false
	}
	field := ServiceField{Name: forms[0].Text}
	switch typeNode := forms[1]; typeNode.Kind {
	case sexp.Symbol:
		field.Type = typeNode.Text
	case sexp.List:
		typeForms := typeNode.Forms()
		if len(typeForms) == 0 || typeForms[0].Kind != sexp.Symbol {
			return ServiceField{}, false
		}
		field.Type = typeForms[0].Text
		if len(typeForms) >= 2 {
			field.HasDefault = true
			field.Default = rawText(src, typeForms[1])
			field.Opaque = typeForms[1].Kind == sexp.Symbol
		}
	default:
		return ServiceField{}, false
	}
	// The field clause is (name type-expr docstring options...). Extra
	// options such as (sanitizer ...) or (serializer ...) may sit before or
	// after the docstring, so the first string form after the type cell is
	// the docstring.
	for _, option := range forms[2:] {
		if option.Kind != sexp.String {
			continue
		}
		if value, ok := option.Value(); ok {
			field.Doc = strings.TrimSpace(value)
		}
		break
	}
	return field, true
}

func isControl(node *sexp.Node) bool {
	if node == nil || node.Kind != sexp.List {
		return false
	}
	return controlForms[node.Head()]
}

func field(form *sexp.Node, head string) *sexp.Node {
	for _, node := range form.Forms() {
		if node.Head() == head {
			return node
		}
	}
	return nil
}

func fieldString(form *sexp.Node, head string) (value string, ok, present bool) {
	node := field(form, head)
	if node == nil {
		return "", false, false
	}
	forms := node.Forms()
	if len(forms) < 2 {
		return "", false, true
	}
	value, ok = forms[1].Value()
	return value, ok, true
}

func optionalString(form *sexp.Node, head string, bad bool) (string, bool) {
	value, ok, present := fieldString(form, head)
	if !present {
		return "", bad
	}
	if !ok {
		return "", true
	}
	return value, bad
}

func licenseText(src *sexp.Source, node *sexp.Node) string {
	atoms := atomTexts(node, "license")
	if len(atoms) == 0 {
		return ""
	}
	return strings.Join(atoms, ", ")
}

func atomTexts(node *sexp.Node, head string) []string {
	if node == nil {
		return nil
	}
	var out []string
	var walk func(*sexp.Node)
	walk = func(n *sexp.Node) {
		switch n.Kind {
		case sexp.String:
			if value, ok := n.Value(); ok {
				out = append(out, value)
			}
		case sexp.Symbol:
			if n.Text != "" && !strings.HasPrefix(n.Text, "#:") && !controlForms[n.Text] {
				out = append(out, n.Text)
			}
		case sexp.Quote:
			for _, child := range n.Children {
				walk(child)
			}
		case sexp.List:
			forms := n.Forms()
			start := 0
			if len(forms) > 0 && forms[0].Kind == sexp.Symbol &&
				(forms[0].Text == head || controlForms[forms[0].Text]) {
				start = 1
			}
			for _, child := range forms[start:] {
				walk(child)
			}
		}
	}
	walk(node)
	return dedupe(out)
}

func inputNames(src *sexp.Source, pkg *sexp.Node) []string {
	var out []string
	for _, head := range []string{"inputs", "propagated-inputs"} {
		node := field(pkg, head)
		if node != nil {
			out = append(out, inputNamesOf(node)...)
		}
	}
	return dedupe(out)
}

func inputNamesOf(node *sexp.Node) []string {
	var out []string
	var walk func(*sexp.Node)
	walk = func(n *sexp.Node) {
		switch n.Kind {
		case sexp.Symbol:
			if inputSymbol(n.Text) {
				out = append(out, n.Text)
			}
		case sexp.Quote:
			for _, child := range n.Children {
				walk(child)
			}
		case sexp.List:
			forms := n.Forms()
			start := 0
			if len(forms) > 0 && forms[0].Kind == sexp.Symbol && controlForms[forms[0].Text] {
				start = 1
			}
			for _, child := range forms[start:] {
				walk(child)
			}
		}
	}
	walk(node)
	return out
}

func inputSymbol(symbol string) bool {
	return symbol != "" &&
		!strings.HasPrefix(symbol, "#:") &&
		!strings.HasPrefix(symbol, "%") &&
		!strings.HasSuffix(symbol, "?") &&
		!controlForms[symbol]
}

func emptyInputs(node *sexp.Node) bool {
	forms := node.Forms()
	if len(forms) < 2 {
		return true
	}
	value := forms[1]
	if value.Kind == sexp.Quote {
		inner := value.Forms()
		return len(inner) == 0 || (len(inner) == 1 && inner[0].Kind == sexp.List && len(inner[0].Forms()) == 0)
	}
	if value.Kind == sexp.List && len(value.Forms()) == 0 {
		return true
	}
	return false
}

func rawText(src *sexp.Source, node *sexp.Node) string {
	if node == nil || node.Start < 0 || node.End > len(src.Data) || node.Start > node.End {
		return ""
	}
	return strings.TrimSpace(string(src.Data[node.Start:node.End]))
}

func dedupe(items []string) []string {
	if len(items) < 2 {
		return items
	}
	seen := make(map[string]bool, len(items))
	out := items[:0]
	for _, item := range items {
		if item == "" || seen[item] {
			continue
		}
		seen[item] = true
		out = append(out, item)
	}
	return out
}
