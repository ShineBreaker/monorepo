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

// renameSpan is one symbol occurrence to replace.
type renameSpan struct {
	start int
	end   int
}

// renameFile is one scanned .scm file: its original bytes, parsed source,
// the symbol spans to rewrite and the number of comment mentions left
// untouched for the report.
type renameFile struct {
	old      []byte
	spans    []renameSpan
	comments int
	captured *sexp.Node
}

// renameDefine rewrites one top-level define name and every reference to
// it in the repository. References are found by walking symbol nodes and
// asking the model's own resolver, never by a textual replace; a symbol
// bound by an enclosing let/lambda is skipped, comments stay as prose, and
// quoted data, quasiquote data and gexp template symbols are not
// references. Descriptor files under gui-center/modules name the define in
// (define 'name), which is rewritten by a dedicated pass. A file that
// cannot be read or parsed is reported and skipped, except the target file
// itself.
func (m *Model) renameDefine(file, oldName, newName string) (RenameReport, error) {
	var report RenameReport
	if m == nil || m.Repo == nil {
		return report, fmt.Errorf("仓库为空: %w", errs.ErrValidation)
	}
	rel, err := cleanChangePath(file)
	if err != nil {
		return report, err
	}
	if !validSymbolToken(oldName) || !validSymbolToken(newName) || oldName == newName {
		return report, fmt.Errorf("define 名 %q → %q 无效: %w", oldName, newName, errs.ErrValidation)
	}
	if len(m.defines[newName]) > 0 {
		return report, fmt.Errorf("define %s 已存在: %w", newName, errs.ErrValidation)
	}

	files, skipped, err := m.renameFiles(rel, oldName, newName)
	if err != nil {
		return report, err
	}
	target := files[rel]
	if target == nil {
		return report, fmt.Errorf("%s 不在仓库里: %w", rel, errs.ErrNotFound)
	}
	if len(target.spans) == 0 {
		return report, fmt.Errorf("%s 没有 define %s: %w", rel, oldName, errs.ErrNotFound)
	}
	for _, f := range files {
		report.Comments += f.comments
		report.References += len(f.spans)
	}

	rels := make([]string, 0, len(files))
	for name := range files {
		rels = append(rels, name)
	}
	sort.Strings(rels)
	for _, name := range rels {
		f := files[name]
		if len(f.spans) == 0 {
			continue
		}
		data := applyRename(f.old, f.spans, newName)
		change, err := renameChange(name, f.old, data, fmt.Sprintf("重命名 define %s → %s（注释提及 %d 处未改）", oldName, newName, report.Comments), "rename:"+oldName)
		if err != nil {
			return report, err
		}
		report.Changes = append(report.Changes, change)
	}
	report.Skipped = skipped
	return report, nil
}

// renameFiles parses every .scm in the repository and collects the target
// define plus references. A malformed or unreadable file other than the
// target is reported in skipped and the walk continues; the target file
// must parse. Descriptor files additionally get their (define 'name)
// entries rewritten.
func (m *Model) renameFiles(targetRel, oldName, newName string) (map[string]*renameFile, []RenameSkipped, error) {
	root, err := os.OpenRoot(m.Repo.Root)
	if err != nil {
		return nil, nil, err
	}
	defer root.Close()
	paths := map[string]bool{targetRel: true}
	err = fs.WalkDir(root.FS(), ".", func(path string, d fs.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if d.IsDir() {
			if d.Name() == ".git" || path == "tmp" {
				return fs.SkipDir
			}
		} else if strings.HasSuffix(d.Name(), ".scm") {
			paths[path] = true
		}
		return nil
	})
	if err != nil {
		return nil, nil, err
	}
	out := make(map[string]*renameFile, len(paths))
	var skipped []RenameSkipped
	// The target file's own module name decides which import clauses of
	// other files rewrite their binding lists; a plain load file has no
	// module and only its references rewrite.
	var targetModPath []string
	targetFile := m.Files[targetRel]
	if targetFile == nil {
		targetFile, _ = readFile(root, targetRel)
	}
	if targetFile != nil && targetFile.Src != nil {
		if info := parseModuleInfo(targetFile); info != nil {
			targetModPath = info.name
		}
	}
	for rel := range paths {
		file := m.Files[rel]
		if file == nil {
			file, err = readFile(root, rel)
			if err != nil {
				if rel == targetRel {
					return nil, nil, fmt.Errorf("%s: %w", rel, err)
				}
				skipped = append(skipped, RenameSkipped{File: rel, Reason: err.Error()})
				continue
			}
		}
		src := file.Src
		f := &renameFile{old: file.Data}
		f.comments = countCommentMentions(src.Root, oldName)
		ownOld := false
		targetForm := false
		for _, form := range src.Root.Forms() {
			name, ok := form.DefineName()
			if !ok {
				continue
			}
			if name == newName {
				return nil, nil, fmt.Errorf("define %s 已存在于 %s: %w", newName, rel, errs.ErrValidation)
			}
			if name != oldName {
				continue
			}
			if rel == targetRel {
				if targetForm {
					return nil, nil, fmt.Errorf("%s 有多个 define %s: %w", rel, oldName, errs.ErrValidation)
				}
				targetForm = true
				target, _ := form.VariableDefinition()
				if target == nil {
					return nil, nil, fmt.Errorf("%s 的 %s 不是变量 define: %w", rel, oldName, errs.ErrUnsupportedShape)
				}
				if _, col := src.LineCol(form.Start); col != 1 {
					return nil, nil, fmt.Errorf("%s 的 define %s 不在列 0: %w", rel, oldName, errs.ErrUnsupportedShape)
				}
				f.spans = append(f.spans, renameSpan{start: target.Start, end: target.End})
			} else {
				ownOld = true
			}
		}
		if m.isDescriptorFile(rel) {
			for _, form := range src.Root.Forms() {
				walkDescriptorRename(form, oldName, f)
			}
		}
		if rel == targetRel && !targetForm {
			return nil, nil, fmt.Errorf("%s 没有 define %s: %w", rel, oldName, errs.ErrNotFound)
		}
		// References are decided per occurrence. Module syntax positions
		// (name segments, prefixes) never rewrite; the binding lists of
		// the target module's import clauses and of re-export clauses
		// rewrite by position because they name the binding being
		// renamed, not the reference the file resolves.
		uses := moduleUsesOf(m.symbols, file)
		syntaxPos := make(map[int]bool)
		entries := make(map[int]bool)
		importsTarget := false
		var reexportNodes []*sexp.Node
		if info := parseModuleInfo(file); info != nil {
			for pos := range info.syntaxPos {
				syntaxPos[pos] = true
			}
			for _, nodes := range info.reexport {
				reexportNodes = append(reexportNodes, nodes...)
			}
		} else {
			moduleNamePositions(syntaxPos, uses)
		}
		for _, use := range uses {
			if len(targetModPath) > 0 && equalModulePath(use.path, targetModPath) {
				importsTarget = true
				for _, entry := range append(append(append([]*sexp.Node(nil), use.sel...), use.hide...), use.auto...) {
					entries[entry.Start] = true
				}
			}
		}
		loaded := m.Files[rel] != nil
		scan := &renameScan{
			file: rel, target: targetRel, oldName: oldName, newName: newName,
			targetModPath: targetModPath, loaded: loaded, ownOld: ownOld, m: m, uses: uses,
			syntaxPos: syntaxPos, entries: entries, reexportNodes: reexportNodes,
			importsTarget: importsTarget,
		}
		walker := &symWalker{visit: scan.visit(f)}
		for _, form := range src.Root.Forms() {
			if name, value := form.VariableDefinition(); name != nil && rel == targetRel && name.Text == oldName {
				walker.walkScope(value, nil)
			} else {
				walker.walkScope(form, nil)
			}
		}
		if f.captured != nil {
			line, col := src.LineCol(f.captured.Start)
			return nil, nil, fmt.Errorf("%s:%d:%d 的引用会落到局部变量 %s: %w", rel, line, col, newName, errs.ErrValidation)
		}
		out[rel] = f
	}
	sort.Slice(skipped, func(i, j int) bool { return skipped[i].File < skipped[j].File })
	return out, skipped, nil
}

// isDescriptorFile reports a file under the repository's descriptor
// directory. Its (define 'name) entries name config defines.
func (m *Model) isDescriptorFile(rel string) bool {
	dir := strings.TrimSuffix(filepath.ToSlash(m.Repo.DescriptorDir), "/")
	if dir == "" || !strings.HasSuffix(rel, ".scm") {
		return false
	}
	return strings.HasPrefix(rel, dir+"/")
}

// walkDescriptorRename rewrites the (define 'name) entries of a descriptor
// file: the quoted symbol is a reference to the config define, not ordinary
// data. Other quoted values in the file stay untouched, so the rule is the
// exact shape (define '<old name>), not the quote syntax in general.
func walkDescriptorRename(n *sexp.Node, oldName string, f *renameFile) {
	if n == nil || n.Kind != sexp.List || n.Prefix != "" {
		return
	}
	if q := n.SingleArgument("define"); q != nil {
		if q.Kind == sexp.Quote && q.Prefix == "'" && len(q.Children) == 1 &&
			q.Children[0].Kind == sexp.Symbol && q.Children[0].Text == oldName {
			f.spans = append(f.spans, renameSpan{start: q.Children[0].Start, end: q.Children[0].End})
		}
	}
	for _, form := range n.Forms() {
		walkDescriptorRename(form, oldName, f)
	}
}

// renameScan carries the per-file facts a reference decision needs: the
// file's module syntax positions, the binding list entries of imports
// of the target module, and whether the file is part of the load graph.
type renameScan struct {
	file, target  string
	oldName       string
	newName       string
	targetModPath []string
	loaded        bool
	ownOld        bool
	m             *Model
	uses          []*moduleUse
	syntaxPos     map[int]bool
	entries       map[int]bool
	reexportNodes []*sexp.Node
	importsTarget bool
}

// refersToTarget resolves the written occurrence in the scan file and
// reports whether it lands on the target define. Unloaded files have no
// resolver state and keep the textual behavior: every free occurrence
// of the name counts unless the unloaded file defines oldName itself.
func (s *renameScan) refersToTarget(written string) bool {
	if !s.loaded {
		return !s.ownOld
	}
	site, ok := s.m.resolveSite(s.file, written)
	return ok && site.file == s.target && site.name == s.oldName
}

// prefixedBase strips the import prefix of the target module off a
// written occurrence, or reports no match.
func (s *renameScan) prefixedBase(written string) (string, bool) {
	if len(s.targetModPath) == 0 {
		return "", false
	}
	for _, use := range s.uses {
		if use.prefix == "" || !equalModulePath(use.path, s.targetModPath) {
			continue
		}
		if strings.HasPrefix(written, use.prefix) && written[len(use.prefix):] == s.oldName {
			return use.prefix, true
		}
	}
	return "", false
}

// renameVisit collects the spans the unified lexical walker reports. A
// reference inside the scope of a local binding of the written name
// never arrives; one inside the scope of newName would be captured by
// the rename and stops it. Module name segments never rewrite. Binding
// list entries of imports of the target module and of re-export clauses
// rewrite by position; everything else resolves through the model, and
// a reference written through the import's prefix rewrites only the
// unprefixed tail.
func (s *renameScan) visit(f *renameFile) func(*symVisit) {
	return func(v *symVisit) {
		if f.captured != nil {
			return
		}
		written := v.Node.Text
		if strings.HasPrefix(written, "#:") || s.syntaxPos[v.Node.Start] {
			return
		}
		if scopeBound(v.Scope, written) {
			return
		}
		span := renameSpan{start: v.Node.Start, end: v.Node.End}
		switch {
		case written == s.oldName && s.entries[v.Node.Start]:
			// A binding list entry of an import of the target module.
		case written == s.oldName && s.importsTarget && s.file != s.target && s.isReexport(v.Node):
			// A re-export clause entry of a file importing the target.
		case written == s.oldName && s.refersToTarget(written):
			// An ordinary reference the resolver lands on the target.
		default:
			prefix, ok := s.prefixedBase(written)
			if !ok || !s.refersToTarget(written) {
				return
			}
			span.start += len(prefix)
		}
		if scopeBound(v.Scope, s.newName) {
			f.captured = v.Node
			return
		}
		f.spans = append(f.spans, span)
	}
}

// isReexport reports whether the node is one of the re-export clause
// entries the file's module declaration carries.
func (s *renameScan) isReexport(n *sexp.Node) bool {
	for _, entry := range s.reexportNodes {
		if entry == n {
			return true
		}
	}
	return false
}

// applyRename applies non-overlapping spans from the end so offsets stay
// valid. Spans are already unique: a define name and its references are
// different nodes.
func applyRename(data []byte, spans []renameSpan, newName string) []byte {
	sort.Slice(spans, func(i, j int) bool { return spans[i].start > spans[j].start })
	for _, span := range spans {
		data = append(append(append([]byte(nil), data[:span.start]...), []byte(newName)...), data[span.end:]...)
	}
	return data
}

func renameChange(rel string, old, new []byte, summary, source string) (Change, error) {
	if err := validateEdit(rel, new); err != nil {
		return Change{}, err
	}
	return Change{File: rel, Old: old, New: new, Summary: summary, Source: source}, nil
}

func countCommentMentions(root *sexp.Node, name string) int {
	count := 0
	var walk func(*sexp.Node)
	walk = func(n *sexp.Node) {
		if n == nil {
			return
		}
		if n.Kind == sexp.Comment {
			count += strings.Count(n.Text, name)
		}
		for _, child := range n.Children {
			walk(child)
		}
	}
	walk(root)
	return count
}
