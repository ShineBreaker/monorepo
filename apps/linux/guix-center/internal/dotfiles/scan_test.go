// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package dotfiles

import (
	"errors"
	"io"
	"os"
	"path/filepath"
	"reflect"
	"sort"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// copyTree copies src into dst, keeping symlinks exactly as they are. The
// fixtures use relative links inside testdata, so a copied tree keeps
// working; tests then mutate the copy per case.
func copyTree(t *testing.T, src, dst string) {
	t.Helper()
	err := filepath.Walk(src, func(path string, info os.FileInfo, err error) error {
		if err != nil {
			return err
		}
		rel, err := filepath.Rel(src, path)
		if err != nil {
			return err
		}
		target := filepath.Join(dst, rel)
		switch {
		case info.Mode()&os.ModeSymlink != 0:
			link, err := os.Readlink(path)
			if err != nil {
				return err
			}
			return os.Symlink(link, target)
		case info.IsDir():
			return os.MkdirAll(target, 0o755)
		default:
			in, err := os.Open(path)
			if err != nil {
				return err
			}
			defer in.Close()
			out, err := os.OpenFile(target, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, info.Mode().Perm())
			if err != nil {
				return err
			}
			defer out.Close()
			_, err = io.Copy(out, in)
			return err
		}
	})
	if err != nil {
		t.Fatalf("copy testdata: %v", err)
	}
}

// fixture copies testdata into a temporary directory and returns the mini
// stow directory and the mini home.
func fixture(t *testing.T) (root, home string) {
	t.Helper()
	dir := t.TempDir()
	copyTree(t, "testdata", dir)
	return filepath.Join(dir, "repo"), filepath.Join(dir, "home")
}

// writeDir writes a tree of files. Keys are slash separated paths relative
// to dir; values are contents.
func writeDir(t *testing.T, dir string, files map[string]string) {
	t.Helper()
	for rel, body := range files {
		path := filepath.Join(dir, filepath.FromSlash(rel))
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(body), 0o644); err != nil {
			t.Fatal(err)
		}
	}
}

func packageByName(t *testing.T, state *State, name string) Package {
	t.Helper()
	for _, pkg := range state.Packages {
		if pkg.Name == name {
			return pkg
		}
	}
	t.Fatalf("package %q not in scan of %d packages", name, len(state.Packages))
	return Package{}
}

// relative turns absolute home paths into paths relative to home, sorted,
// so expectations stay short.
func relative(t *testing.T, home string, paths []string) []string {
	t.Helper()
	var out []string
	for _, p := range paths {
		rel, err := filepath.Rel(home, p)
		if err != nil {
			t.Fatalf("rel %s: %v", p, err)
		}
		out = append(out, filepath.ToSlash(rel))
	}
	sort.Strings(out)
	return out
}

func linkHomes(home string, links []Link) []string {
	var out []string
	for _, link := range links {
		out = append(out, link.HomePath)
	}
	sort.Strings(out)
	return out
}

func TestScanStates(t *testing.T) {
	root, home := fixture(t)
	state, err := Scan(root, home)
	if err != nil {
		t.Fatal(err)
	}
	if state.Root != root {
		t.Errorf("state.Root = %q, want %q", state.Root, root)
	}

	names := make([]string, len(state.Packages))
	for i, pkg := range state.Packages {
		names[i] = pkg.Name
	}
	wantNames := []string{
		"broken", "clash", "folding", "foreign",
		"group/alpha", "half", "realdir", "simple",
	}
	if !reflect.DeepEqual(names, wantNames) {
		t.Fatalf("packages = %v, want %v", names, wantNames)
	}

	tests := []struct {
		name      string
		group     string
		folding   bool
		markers   []string
		complete  bool
		partial   bool
		files     []string // rel:state, sorted
		links     []string // home relative link paths, sorted
		broken    []string // home relative link paths of broken links
		missing   []string // home relative paths
		conflicts []string // home relative paths
	}{
		{
			name:     "simple",
			markers:  []string{MarkerPackage},
			complete: true,
			files:    []string{".config/simple/settings.conf:linked", ".local/bin/simple:linked"},
			links:    []string{".config/simple/settings.conf", ".local/bin/simple"},
		},
		{
			name:     "folding",
			folding:  true,
			markers:  []string{MarkerFolding, MarkerPackage},
			complete: true,
			// Both files are covered by the single folded directory link.
			files: []string{".config/folding/app.conf:linked", ".config/folding/data/extra.conf:linked"},
			links: []string{".config/folding"},
		},
		{
			name:    "half",
			markers: []string{MarkerIgnore, MarkerPackage},
			partial: true,
			files:   []string{".config/half/a.conf:linked", ".config/half/b.conf:missing"},
			links:   []string{".config/half/a.conf"},
			missing: []string{".config/half/b.conf"},
		},
		{
			name:      "clash",
			markers:   []string{MarkerPackage},
			files:     []string{".config/clash/c.conf:conflict"},
			conflicts: []string{".config/clash/c.conf"},
		},
		{
			name:    "broken",
			markers: []string{MarkerPackage},
			partial: true,
			files:   []string{".config/broken/d.conf:broken", ".config/broken/e.conf:linked"},
			links:   []string{".config/broken/d.conf", ".config/broken/e.conf"},
			broken:  []string{".config/broken/d.conf"},
		},
		{
			name:      "foreign",
			markers:   []string{MarkerPackage},
			files:     []string{".config/foreign/f.conf:conflict"},
			conflicts: []string{".config/foreign/f.conf"},
		},
		{
			name:     "realdir",
			folding:  true,
			markers:  []string{MarkerFolding, MarkerPackage},
			complete: true,
			files:    []string{".config/realdir/a.conf:linked", ".config/realdir/b.conf:linked"},
			links:    []string{".config/realdir/a.conf", ".config/realdir/b.conf"},
		},
		{
			name:     "group/alpha",
			group:    "group",
			markers:  []string{MarkerPackage},
			complete: true,
			files:    []string{".config/alpha/a.conf:linked"},
			links:    []string{".config/alpha/a.conf"},
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			pkg := packageByName(t, state, tt.name)
			if pkg.Group != tt.group {
				t.Errorf("Group = %q, want %q", pkg.Group, tt.group)
			}
			if pkg.Folding != tt.folding {
				t.Errorf("Folding = %v, want %v", pkg.Folding, tt.folding)
			}
			if !reflect.DeepEqual(pkg.Markers, tt.markers) {
				t.Errorf("Markers = %v, want %v", pkg.Markers, tt.markers)
			}
			if pkg.Complete != tt.complete {
				t.Errorf("Complete = %v, want %v (files %+v)", pkg.Complete, tt.complete, pkg.Files)
			}
			if pkg.Partial != tt.partial {
				t.Errorf("Partial = %v, want %v", pkg.Partial, tt.partial)
			}

			var files []string
			var broken []string
			for _, file := range pkg.Files {
				files = append(files, file.Rel+":"+string(file.State))
			}
			for _, link := range pkg.Links {
				if filepath.Dir(link.HomePath) == "" {
					t.Fatal("link without a dir")
				}
				if link.Broken {
					rel, err := filepath.Rel(home, link.HomePath)
					if err != nil {
						t.Fatal(err)
					}
					broken = append(broken, filepath.ToSlash(rel))
				}
			}
			sort.Strings(files)
			sort.Strings(broken)
			if !reflect.DeepEqual(files, tt.files) {
				t.Errorf("Files = %v, want %v", files, tt.files)
			}
			if got := relative(t, home, linkHomes(home, pkg.Links)); !reflect.DeepEqual(got, tt.links) {
				t.Errorf("Links = %v, want %v", got, tt.links)
			}
			if !reflect.DeepEqual(broken, tt.broken) {
				t.Errorf("broken links = %v, want %v", broken, tt.broken)
			}
			if got := relative(t, home, pkg.Missing); !reflect.DeepEqual(got, tt.missing) {
				t.Errorf("Missing = %v, want %v", got, tt.missing)
			}
			if got := relative(t, home, pkg.Conflicts); !reflect.DeepEqual(got, tt.conflicts) {
				t.Errorf("Conflicts = %v, want %v", got, tt.conflicts)
			}

			wantPath := filepath.Join(root, filepath.FromSlash(tt.name))
			if pkg.Path != wantPath {
				t.Errorf("Path = %q, want %q", pkg.Path, wantPath)
			}
		})
	}
}

func TestScanFoldLinkTarget(t *testing.T) {
	root, home := fixture(t)
	state, err := Scan(root, home)
	if err != nil {
		t.Fatal(err)
	}
	pkg := packageByName(t, state, "folding")
	if len(pkg.Links) != 1 {
		t.Fatalf("links = %d, want 1", len(pkg.Links))
	}
	link := pkg.Links[0]
	if link.RelTarget != "../../repo/folding/.config/folding" {
		t.Errorf("RelTarget = %q", link.RelTarget)
	}
	if link.HomePath != filepath.Join(home, ".config", "folding") {
		t.Errorf("HomePath = %q", link.HomePath)
	}
}

func TestScanEmptyHomeMissing(t *testing.T) {
	root, home := fixture(t)
	if err := os.RemoveAll(home); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(home, 0o755); err != nil {
		t.Fatal(err)
	}
	state, err := Scan(root, home)
	if err != nil {
		t.Fatal(err)
	}
	for _, pkg := range state.Packages {
		if pkg.Complete {
			t.Errorf("%s: Complete with an empty home", pkg.Name)
		}
		if pkg.Partial {
			t.Errorf("%s: Partial with an empty home", pkg.Name)
		}
		if len(pkg.Links) != 0 {
			t.Errorf("%s: %d links with an empty home", pkg.Name, len(pkg.Links))
		}
	}
	simple := packageByName(t, state, "simple")
	if len(simple.Missing) != 2 {
		t.Errorf("simple missing = %v, want 2", simple.Missing)
	}
}

func TestScanErrors(t *testing.T) {
	root, home := fixture(t)
	if _, err := Scan(filepath.Join(root, "nope"), home); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("missing root err = %v, want ErrNotFound", err)
	}
	if _, err := Scan(root, filepath.Join(home, "nope")); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("missing home err = %v, want ErrNotFound", err)
	}
	file := filepath.Join(t.TempDir(), "not-a-dir")
	if err := os.WriteFile(file, []byte("x"), 0o644); err != nil {
		t.Fatal(err)
	}
	if _, err := Scan(file, home); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("root as file err = %v, want ErrNotFound", err)
	}
}

func TestIgnoreList(t *testing.T) {
	tests := []struct {
		name string
		pkg  string // package dir under testdata/repo, "" for a synthetic list
		rel  string
		skip bool
	}{
		// simple has no .stow-local-ignore, so the built-in list applies.
		{name: "default readme", pkg: "simple", rel: "README.md", skip: true},
		{name: "default license", pkg: "simple", rel: "LICENSE", skip: true},
		{name: "default backup", pkg: "simple", rel: "backup~", skip: true},
		{name: "default git", pkg: "simple", rel: ".git", skip: true},
		{name: "default rcs", pkg: "simple", rel: "RCS", skip: true},
		{name: "default nested git", pkg: "simple", rel: "sub/.git", skip: true},
		{name: "default keeps config", pkg: "simple", rel: ".config/simple/settings.conf"},
		{name: "default keeps agents md", pkg: "simple", rel: "AGENTS.md"},
		// half ships its own list, which replaces the built-in one.
		{name: "local agents", pkg: "half", rel: "AGENTS.md", skip: true},
		{name: "local tmp", pkg: "half", rel: "notes.tmp", skip: true},
		{name: "local nested agents", pkg: "half", rel: "sub/AGENTS.md", skip: true},
		{name: "local replaces default", pkg: "half", rel: "README.md"},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			home := t.TempDir()
			list, err := loadIgnore(filepath.Join("testdata", "repo", tt.pkg), home)
			if err != nil {
				t.Fatal(err)
			}
			if got := list.ignored(tt.rel); got != tt.skip {
				t.Errorf("ignored(%q) = %v, want %v", tt.rel, got, tt.skip)
			}
		})
	}
}

func TestIgnoreListPathPatterns(t *testing.T) {
	list, err := compileIgnore(parseIgnoreFile(strings.Join([]string{
		`\.local/share/secrets-encrypted($|/.*)`,
		`extensions/.*AGENTS\.md$`,
		`^/README.*`,
		`\.git$`,
		`\.tmp$`,
	}, "\n")))
	if err != nil {
		t.Fatal(err)
	}
	tests := []struct {
		rel  string
		skip bool
	}{
		{rel: ".local/share/secrets-encrypted", skip: true},
		{rel: ".local/share/secrets-encrypted/age", skip: true},
		{rel: ".local/share/secrets-encrypted-other"},
		{rel: "extensions/pi/AGENTS.md", skip: true},
		{rel: "extensions/pi/README.md"},
		{rel: "README.md", skip: true},
		{rel: "nested/README.md"},
		{rel: "sub/.git", skip: true},
		{rel: ".config/git/config"},
		// A name pattern is anchored to the whole basename: \.tmp$ only
		// matches a file called .tmp, as stow does.
		{rel: "notes.tmp"},
		{rel: ".tmp", skip: true},
	}
	for _, tt := range tests {
		if got := list.ignored(tt.rel); got != tt.skip {
			t.Errorf("ignored(%q) = %v, want %v", tt.rel, got, tt.skip)
		}
	}
}

func TestIgnoreGlobalList(t *testing.T) {
	home := t.TempDir()
	pkg := t.TempDir()
	if err := os.WriteFile(filepath.Join(home, ".stow-global-ignore"), []byte("^/global-skip$\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	list, err := loadIgnore(pkg, home)
	if err != nil {
		t.Fatal(err)
	}
	if !list.ignored("global-skip") {
		t.Error("global list not used")
	}
	if list.ignored("README.md") {
		t.Error("global list must replace the built-in one")
	}
	// The package's own list wins over the global one.
	if err := os.WriteFile(filepath.Join(pkg, MarkerIgnore), []byte("^/local-skip$\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	list, err = loadIgnore(pkg, home)
	if err != nil {
		t.Fatal(err)
	}
	if !list.ignored("local-skip") {
		t.Error("local list not used")
	}
	if list.ignored("global-skip") {
		t.Error("global list must not override the local one")
	}
}

func TestIgnoreParser(t *testing.T) {
	patterns := parseIgnoreFile(strings.Join([]string{
		"# comment",
		"",
		"  padded  ",
		`\.\#.+       # trailing note`,
		`.+#$`,
		`\#.*\#`,
	}, "\n"))
	want := []string{"padded", `\.#.+`, `.+#$`, `#.*#`}
	if !reflect.DeepEqual(patterns, want) {
		t.Fatalf("patterns = %q, want %q", patterns, want)
	}
}

func TestDefaultRoot(t *testing.T) {
	repo := t.TempDir()
	if got := DefaultRoot(repo); got != filepath.Join(repo, "dotfiles", "mutable") {
		t.Errorf("empty repo: DefaultRoot = %q", got)
	}
	mutable := filepath.Join(repo, "dotfiles", "mutable")
	if err := os.MkdirAll(filepath.Join(mutable, "pkg"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(mutable, "pkg", MarkerPackage), nil, 0o644); err != nil {
		t.Fatal(err)
	}
	if got := DefaultRoot(repo); got != mutable {
		t.Errorf("with dotfiles/mutable: DefaultRoot = %q, want %q", got, mutable)
	}

	bare := t.TempDir()
	if err := os.MkdirAll(filepath.Join(bare, "pkg"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(bare, "pkg", MarkerPackage), nil, 0o644); err != nil {
		t.Fatal(err)
	}
	if got := DefaultRoot(bare); got != bare {
		t.Errorf("bare stow dir: DefaultRoot = %q, want %q", got, bare)
	}
}
