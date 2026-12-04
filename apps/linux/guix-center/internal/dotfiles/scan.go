// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package dotfiles

import (
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// metaNames are the directory names a package walk never descends into:
// stow itself ignores .git through the default ignore list, and the scan
// skips it before walking so a submodule's object store stays untouched.
var metaNames = map[string]bool{".git": true}

// markerInPath is blue's --ignore pattern for the marker files. It is
// applied to the package relative path, so a nested marker is skipped too.
var markerInPath = regexp.MustCompile(`\.stow-(folding|package)$`)

type found struct {
	name  string
	group string
	dir   string
}

func scan(root, home string) (*State, error) {
	rootAbs, err := filepath.Abs(root)
	if err != nil {
		return nil, err
	}
	homeAbs, err := filepath.Abs(home)
	if err != nil {
		return nil, err
	}
	if err := wantDir(rootAbs, "dotfiles 根目录"); err != nil {
		return nil, err
	}
	if err := wantDir(homeAbs, "home"); err != nil {
		return nil, err
	}

	packages, err := discover(rootAbs)
	if err != nil {
		return nil, err
	}
	state := &State{Root: rootAbs}
	for _, f := range packages {
		pkg, err := load(f, homeAbs)
		if err != nil {
			return nil, err
		}
		state.Packages = append(state.Packages, pkg)
	}
	return state, nil
}

func wantDir(dir, what string) error {
	info, err := os.Stat(dir)
	if err != nil {
		if os.IsNotExist(err) {
			return fmt.Errorf("%w: %s %s", errs.ErrNotFound, what, dir)
		}
		return err
	}
	if !info.IsDir() {
		return fmt.Errorf("%w: %s %s 不是目录", errs.ErrNotFound, what, dir)
	}
	return nil
}

// discover lists the packages of the stow directory: every child holding
// .stow-package is a package, and every other child is a grouping
// container whose marked children, one level down, are packages named
// "group/child". Packages come back sorted by name.
func discover(root string) ([]found, error) {
	entries, err := os.ReadDir(root)
	if err != nil {
		return nil, err
	}
	var out []found
	for _, entry := range entries {
		name := entry.Name()
		if metaNames[name] {
			continue
		}
		dir := filepath.Join(root, name)
		info, err := os.Stat(dir)
		if err != nil || !info.IsDir() {
			continue
		}
		if isPackage(dir) {
			out = append(out, found{name: name, dir: dir})
			continue
		}
		children, err := os.ReadDir(dir)
		if err != nil {
			return nil, err
		}
		for _, child := range children {
			childName := child.Name()
			if metaNames[childName] {
				continue
			}
			childDir := filepath.Join(dir, childName)
			childInfo, err := os.Stat(childDir)
			if err != nil || !childInfo.IsDir() {
				continue
			}
			if !isPackage(childDir) {
				continue
			}
			out = append(out, found{
				name:  name + "/" + childName,
				group: name,
				dir:   childDir,
			})
		}
	}
	sort.Slice(out, func(i, j int) bool { return out[i].name < out[j].name })
	return out, nil
}

// isPackage says whether dir holds the package marker.
func isPackage(dir string) bool {
	_, err := os.Stat(filepath.Join(dir, MarkerPackage))
	return err == nil
}

func load(f found, home string) (Package, error) {
	pkg := Package{Name: f.name, Group: f.group, Path: f.dir}

	for _, marker := range []string{MarkerFolding, MarkerIgnore, MarkerPackage} {
		if _, err := os.Stat(filepath.Join(f.dir, marker)); err == nil {
			pkg.Markers = append(pkg.Markers, marker)
		}
	}
	pkg.Folding = hasMarker(pkg.Markers, MarkerFolding)

	rule, err := loadIgnore(f.dir, home)
	if err != nil {
		return Package{}, err
	}
	entries, err := walkPackage(f.dir, rule)
	if err != nil {
		return Package{}, err
	}

	pkg.Files, pkg.Links, pkg.Missing, pkg.Conflicts = classify(f.dir, home, entries)
	linked, broken := 0, 0
	for _, file := range pkg.Files {
		switch file.State {
		case Linked:
			linked++
		case Broken:
			broken++
		}
	}
	pkg.Complete = len(pkg.Missing) == 0 && len(pkg.Conflicts) == 0 && broken == 0
	pkg.Partial = !pkg.Complete && linked > 0
	return pkg, nil
}

func hasMarker(markers []string, marker string) bool {
	for _, m := range markers {
		if m == marker {
			return true
		}
	}
	return false
}

// entry is one deployable node of a package. Dirs are kept so the folder
// structure is known, but only files become links.
type entry struct {
	rel string // slash separated, relative to the package root
	dir bool
}

// walkPackage lists the deployable nodes of a package, pruning ignored
// directories the way stow does: an ignored directory is never entered.
func walkPackage(dir string, rule ignoreList) ([]entry, error) {
	var out []entry
	var walk func(abs, rel string) error
	walk = func(abs, rel string) error {
		nodes, err := os.ReadDir(abs)
		if err != nil {
			return err
		}
		for _, node := range nodes {
			crel := node.Name()
			if rel != "" {
				crel = rel + "/" + node.Name()
			}
			if rule.ignored(crel) || markerInPath.MatchString(crel) {
				continue
			}
			nodeAbs := filepath.Join(abs, node.Name())
			info, err := os.Lstat(nodeAbs)
			if err != nil {
				return err
			}
			if info.IsDir() {
				out = append(out, entry{rel: crel, dir: true})
				if err := walk(nodeAbs, crel); err != nil {
					return err
				}
				continue
			}
			out = append(out, entry{rel: crel})
		}
		return nil
	}
	err := walk(dir, "")
	return out, err
}

// classify decides the home state of every deployable file. A file is
// linked when a symlink of ours covers it, either directly or through a
// folded directory link above it; broken when the covering link resolves
// to another path; conflicted when something stow does not own is in the
// way; missing when nothing is there.
func classify(pkgDir, home string, entries []entry) (files []File, links []Link, missing, conflicts []string) {
	byHome := map[string]Link{}
	conflictSet := map[string]bool{}

	for _, e := range entries {
		if e.dir {
			continue
		}
		pkgPath := filepath.Join(pkgDir, filepath.FromSlash(e.rel))
		homePath := filepath.Join(home, filepath.FromSlash(e.rel))
		state, link, blocked := resolve(pkgDir, home, e.rel, pkgPath, homePath)
		if blocked != "" {
			conflictSet[blocked] = true
		}
		if link != nil {
			if _, seen := byHome[link.HomePath]; !seen {
				byHome[link.HomePath] = *link
			}
		}
		switch state {
		case Missing:
			missing = append(missing, homePath)
		case Conflicted:
			if blocked == "" {
				conflictSet[homePath] = true
			}
		}
		files = append(files, File{Rel: e.rel, HomePath: homePath, State: state})
	}

	for _, link := range byHome {
		links = append(links, link)
	}
	sort.Slice(links, func(i, j int) bool { return links[i].HomePath < links[j].HomePath })
	sort.Slice(files, func(i, j int) bool { return files[i].Rel < files[j].Rel })
	for p := range conflictSet {
		conflicts = append(conflicts, p)
	}
	sort.Strings(conflicts)
	sort.Strings(missing)
	return files, links, missing, conflicts
}

// resolve returns the state of one file, the link covering it (nil for
// missing and for foreign entries), and the home path that blocks it when
// the state is Conflicted.
func resolve(pkgDir, home, rel, pkgPath, homePath string) (FileState, *Link, string) {
	parts := strings.Split(rel, "/")
	for i := 1; i < len(parts); i++ {
		prel := strings.Join(parts[:i], "/")
		prefix := filepath.Join(home, filepath.FromSlash(prel))
		info, err := os.Lstat(prefix)
		if err != nil {
			if os.IsNotExist(err) {
				return Missing, nil, ""
			}
			return Conflicted, nil, prefix
		}
		if info.Mode()&os.ModeSymlink == 0 {
			if info.IsDir() {
				continue
			}
			return Conflicted, nil, prefix
		}
		link, ours := coveringLink(prefix, pkgDir, prel)
		if !ours {
			return Conflicted, nil, prefix
		}
		if link.Broken {
			return Broken, &link, ""
		}
		return Linked, &link, ""
	}

	info, err := os.Lstat(homePath)
	if err != nil {
		if os.IsNotExist(err) {
			return Missing, nil, ""
		}
		return Conflicted, nil, homePath
	}
	if info.Mode()&os.ModeSymlink == 0 {
		return Conflicted, nil, homePath
	}
	link, ours := coveringLink(homePath, pkgDir, rel)
	if !ours {
		return Conflicted, nil, homePath
	}
	if link.Broken || !samePath(resolveTarget(homePath, link.RelTarget), pkgPath) {
		link.Broken = true
		return Broken, &link, ""
	}
	return Linked, &link, ""
}

// coveringLink reads the symlink at homePath and reports whether it points
// into the package. Broken is set when the resolved path is not the
// expected one or does not exist.
func coveringLink(homePath, pkgDir, rel string) (Link, bool) {
	target, err := os.Readlink(homePath)
	if err != nil {
		return Link{}, false
	}
	resolved := resolveTarget(homePath, target)
	if !inside(pkgDir, resolved) {
		return Link{}, false
	}
	want := filepath.Join(pkgDir, filepath.FromSlash(rel))
	_, statErr := os.Stat(resolved)
	return Link{
		HomePath:  homePath,
		RelTarget: target,
		Broken:    !samePath(resolved, want) || statErr != nil,
	}, true
}

// resolveTarget resolves a symlink target against the directory holding
// the link, which is what the kernel does for a relative target.
func resolveTarget(homePath, target string) string {
	if filepath.IsAbs(target) {
		return filepath.Clean(target)
	}
	return filepath.Join(filepath.Dir(homePath), target)
}

// inside says whether p is dir or below it.
func inside(dir, p string) bool {
	rel, err := filepath.Rel(dir, p)
	if err != nil {
		return false
	}
	return rel == "." || (rel != ".." && !strings.HasPrefix(rel, ".."+string(filepath.Separator)))
}

func samePath(a, b string) bool {
	return filepath.Clean(a) == filepath.Clean(b)
}

func defaultRoot(repoRoot string) string {
	candidates := []string{
		filepath.Join(repoRoot, "dotfiles", "mutable"),
		repoRoot,
	}
	for _, candidate := range candidates {
		if hasPackage(candidate) {
			return candidate
		}
	}
	return candidates[0]
}

// hasPackage reports whether dir itself, or a child, holds a package
// marker. It is only used to pick a default root and stays shallow.
func hasPackage(dir string) bool {
	if isPackage(dir) {
		return true
	}
	entries, err := os.ReadDir(dir)
	if err != nil {
		return false
	}
	for _, entry := range entries {
		if !entry.IsDir() || metaNames[entry.Name()] {
			continue
		}
		if isPackage(filepath.Join(dir, entry.Name())) {
			return true
		}
	}
	return false
}
