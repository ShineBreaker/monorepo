// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// writeRepoFiles writes files (repository-relative path to content) under a
// fresh root and returns it, making the directories they need.
func writeRepoFiles(t *testing.T, files map[string]string) string {
	t.Helper()
	root := t.TempDir()
	for rel, content := range files {
		path := filepath.Join(root, filepath.FromSlash(rel))
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	return root
}

// openWant is the layout an open must produce; Hosts holds the host names.
type openWant struct {
	Entry      string
	HomeEntry  string
	ActiveHost string
	LoadPaths  []string
	Channels   string
	Lock       string
	Manifest   bool
	Hosts      []string
}

func checkRepo(t *testing.T, repo *Repo, want openWant) {
	t.Helper()
	if repo.Entry != want.Entry {
		t.Errorf("Entry = %q, want %q", repo.Entry, want.Entry)
	}
	if repo.HomeEntry != want.HomeEntry {
		t.Errorf("HomeEntry = %q, want %q", repo.HomeEntry, want.HomeEntry)
	}
	if repo.ActiveHost != want.ActiveHost {
		t.Errorf("ActiveHost = %q, want %q", repo.ActiveHost, want.ActiveHost)
	}
	if strings.Join(repo.LoadPaths, ",") != strings.Join(want.LoadPaths, ",") {
		t.Errorf("LoadPaths = %q, want %q", repo.LoadPaths, want.LoadPaths)
	}
	if repo.Channels != want.Channels {
		t.Errorf("Channels = %q, want %q", repo.Channels, want.Channels)
	}
	if repo.Lock != want.Lock {
		t.Errorf("Lock = %q, want %q", repo.Lock, want.Lock)
	}
	if (repo.ManifestFile != "") != want.Manifest {
		t.Errorf("ManifestFile = %q, want set=%v", repo.ManifestFile, want.Manifest)
	}
	var names []string
	for _, host := range repo.Hosts {
		names = append(names, host.Name)
	}
	if strings.Join(names, ",") != strings.Join(want.Hosts, ",") {
		t.Errorf("Hosts = %q, want %q", names, want.Hosts)
	}
}

func TestOpenWithoutManifest(t *testing.T) {
	tests := []struct {
		name  string
		files map[string]string
		host  string
		want  openWant
	}{
		{
			name:  "config entry",
			files: map[string]string{"config.scm": ";; 入口\n"},
			want:  openWant{Entry: "config.scm"},
		},
		{
			name:  "system entry fallback",
			files: map[string]string{"system.scm": ";; 入口\n"},
			want:  openWant{Entry: "system.scm"},
		},
		{
			name:  "root home is picked up",
			files: map[string]string{"config.scm": ";;\n", "home.scm": ";;\n"},
			want:  openWant{Entry: "config.scm", HomeEntry: "home.scm"},
		},
		{
			name:  "channels and lock probe",
			files: map[string]string{"config.scm": ";;\n", "source/channel.scm": "()\n", "source/channel.lock": "()\n"},
			want:  openWant{Entry: "config.scm", Channels: "source/channel.scm", Lock: "source/channel.lock"},
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			root := writeRepoFiles(t, tc.files)
			repo, err := OpenWithHost(root, tc.host)
			if err != nil {
				t.Fatal(err)
			}
			checkRepo(t, repo, tc.want)
		})
	}
}

// repoManifest is the manifest of the acceptance criteria: a default entry, a
// default home entry, repository-wide -L directories and two hosts.
const repoManifest = `;;; 仓库清单
((entry . "systems/thinkpad.scm")
 (home-entry . "home/thinkpad.scm")
 (load-paths "." "modules")
 (channels . "channels.scm")
 (lock . "channel.lock")
 (hosts
  ((name . "thinkpad")
   (title . "ThinkPad X1")
   (entry . "systems/thinkpad.scm")
   (home-entry . "home/thinkpad.scm")
   (load-paths "." "modules"))
  ((name . "desktop")
   (title . "Desktop")
   (entry . "systems/desktop.scm"))))
`

// manifestRepo is a repository with two hosts, a root home.scm none of them
// may pick up, and the files repoManifest names.
func manifestRepo(t *testing.T, manifest string) string {
	t.Helper()
	return writeRepoFiles(t, map[string]string{
		"guix-center/repo.scm": manifest,
		"systems/thinkpad.scm": ";;\n",
		"systems/desktop.scm":  ";;\n",
		"home/thinkpad.scm":    ";;\n",
		"home.scm":             ";; 根 Home，主机未声明 home-entry 时不得使用\n",
		"modules/a.scm":        ";;\n",
		"channels.scm":         "()\n",
		"channel.lock":         "()\n",
	})
}

func TestOpenManifestDefaultEntry(t *testing.T) {
	root := manifestRepo(t, repoManifest)
	repo, err := Open(root)
	if err != nil {
		t.Fatal(err)
	}
	checkRepo(t, repo, openWant{
		Entry:     "systems/thinkpad.scm",
		HomeEntry: "home/thinkpad.scm",
		LoadPaths: []string{".", "modules"},
		Channels:  "channels.scm",
		Lock:      "channel.lock",
		Manifest:  true,
		Hosts:     []string{"thinkpad", "desktop"},
	})
	if repo.ManifestFile != "guix-center/repo.scm" {
		t.Errorf("ManifestFile = %q", repo.ManifestFile)
	}
	if repo.Hosts[0].Title != "ThinkPad X1" || repo.Hosts[1].Title != "Desktop" {
		t.Errorf("titles = %q, %q", repo.Hosts[0].Title, repo.Hosts[1].Title)
	}
	if !filepath.IsAbs(repo.Root) {
		t.Errorf("Root = %q, want absolute", repo.Root)
	}
}

func TestOpenManifestHosts(t *testing.T) {
	root := manifestRepo(t, repoManifest)
	tests := []struct {
		name string
		host string
		want openWant
	}{
		{
			name: "explicit host",
			host: "thinkpad",
			want: openWant{
				Entry:      "systems/thinkpad.scm",
				HomeEntry:  "home/thinkpad.scm",
				ActiveHost: "thinkpad",
				LoadPaths:  []string{".", "modules"},
				Channels:   "channels.scm",
				Lock:       "channel.lock",
				Manifest:   true,
				Hosts:      []string{"thinkpad", "desktop"},
			},
		},
		{
			// desktop declares no home-entry and the root home.scm belongs to
			// no host, so the embedded Home stays embedded.
			name: "host without home entry",
			host: "desktop",
			want: openWant{
				Entry:      "systems/desktop.scm",
				ActiveHost: "desktop",
				LoadPaths:  []string{".", "modules"},
				Channels:   "channels.scm",
				Lock:       "channel.lock",
				Manifest:   true,
				Hosts:      []string{"thinkpad", "desktop"},
			},
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			repo, err := OpenWithHost(root, tc.host)
			if err != nil {
				t.Fatal(err)
			}
			checkRepo(t, repo, tc.want)
		})
	}
}

func TestOpenManifestFirstHostWithoutDefaultEntry(t *testing.T) {
	manifest := `((hosts
  ((name . "thinkpad")
   (entry . "systems/thinkpad.scm")
   (home-entry . "home/thinkpad.scm")
   (load-paths "modules"))
  ((name . "desktop")
   (entry . "systems/desktop.scm"))))
`
	root := manifestRepo(t, manifest)
	deflt, err := Open(root)
	if err != nil {
		t.Fatal(err)
	}
	checkRepo(t, deflt, openWant{
		Entry:      "systems/thinkpad.scm",
		HomeEntry:  "home/thinkpad.scm",
		ActiveHost: "thinkpad",
		LoadPaths:  []string{"modules"},
		Channels:   "channels.scm",
		Lock:       "channel.lock",
		Manifest:   true,
		Hosts:      []string{"thinkpad", "desktop"},
	})
	desktop, err := OpenWithHost(root, "desktop")
	if err != nil {
		t.Fatal(err)
	}
	checkRepo(t, desktop, openWant{
		Entry:      "systems/desktop.scm",
		ActiveHost: "desktop",
		Channels:   "channels.scm",
		Lock:       "channel.lock",
		Manifest:   true,
		Hosts:      []string{"thinkpad", "desktop"},
	})
}

// TestOpenManifestDottedLists checks the (KEY . (ITEMS)) spelling next to
// the (KEY ITEM …) one: both declare the same hosts and -L directories.
func TestOpenManifestDottedLists(t *testing.T) {
	manifest := `((load-paths . ("modules"))
 (hosts . (((name . "thinkpad")
            (entry . "systems/thinkpad.scm")
            (home-entry . "home/thinkpad.scm")))))`
	repo, err := Open(manifestRepo(t, manifest))
	if err != nil {
		t.Fatal(err)
	}
	checkRepo(t, repo, openWant{
		Entry:      "systems/thinkpad.scm",
		HomeEntry:  "home/thinkpad.scm",
		ActiveHost: "thinkpad",
		LoadPaths:  []string{"modules"},
		Channels:   "channels.scm",
		Lock:       "channel.lock",
		Manifest:   true,
		Hosts:      []string{"thinkpad"},
	})
}

func TestOpenManifestDeclaredEmptyHome(t *testing.T) {
	tests := []struct {
		name     string
		manifest string
		host     string
		want     openWant
	}{
		{
			name:     "top-level empty home-entry",
			manifest: `((entry . "systems/thinkpad.scm") (home-entry . ""))`,
			want: openWant{
				Entry:    "systems/thinkpad.scm",
				Channels: "channels.scm",
				Lock:     "channel.lock",
				Manifest: true,
			},
		},
		{
			name: "host empty home-entry wins over the default",
			manifest: `((home-entry . "home/thinkpad.scm")
 (hosts ((name . "a") (entry . "systems/thinkpad.scm") (home-entry . ""))
        ((name . "b") (entry . "systems/desktop.scm"))))`,
			host: "a",
			want: openWant{
				Entry:      "systems/thinkpad.scm",
				ActiveHost: "a",
				Channels:   "channels.scm",
				Lock:       "channel.lock",
				Manifest:   true,
				Hosts:      []string{"a", "b"},
			},
		},
		{
			// The default home-entry belongs to the manifest's own entry, not
			// to a machine that declares another system config.
			name: "host without home-entry ignores the default",
			manifest: `((home-entry . "home/thinkpad.scm")
 (hosts ((name . "a") (entry . "systems/thinkpad.scm"))
        ((name . "b") (entry . "systems/desktop.scm"))))`,
			host: "b",
			want: openWant{
				Entry:      "systems/desktop.scm",
				ActiveHost: "b",
				Channels:   "channels.scm",
				Lock:       "channel.lock",
				Manifest:   true,
				Hosts:      []string{"a", "b"},
			},
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			repo, err := OpenWithHost(manifestRepo(t, tc.manifest), tc.host)
			if err != nil {
				t.Fatal(err)
			}
			checkRepo(t, repo, tc.want)
		})
	}
}

func TestOpenManifestUnknownHost(t *testing.T) {
	root := manifestRepo(t, repoManifest)
	if _, err := OpenWithHost(root, "srv"); !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("未知主机 err = %v, want ErrNotFound", err)
	}
	// A host without a manifest cannot be selected either.
	plain := writeRepoFiles(t, map[string]string{"config.scm": ";;\n"})
	if _, err := OpenWithHost(plain, "thinkpad"); !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("无清单的未知主机 err = %v, want ErrNotFound", err)
	}
}

func TestOpenManifestMissingRootEntry(t *testing.T) {
	root := writeRepoFiles(t, map[string]string{"README.md": "x\n"})
	if _, err := Open(root); !errors.Is(err, errs.ErrNotFound) {
		t.Fatalf("err = %v, want ErrNotFound", err)
	}
}

// TestOpenManifestInvalid checks the shapes the manifest refuses instead of
// guessing: a broken reader error, a top-level form that is not a table, an
// unknown key and a missing entry file.
func TestOpenManifestInvalid(t *testing.T) {
	tests := []struct {
		name     string
		manifest string
		want     error
	}{
		{"syntax error", `((entry . "systems/thinkpad.scm")`, errs.ErrValidation},
		{"two top-level forms", `((entry . "systems/thinkpad.scm")) ((entry . "x"))`, errs.ErrValidation},
		{"not a table", `42`, errs.ErrValidation},
		{"unknown key", `((entry . "systems/thinkpad.scm") (home-enty . "home/thinkpad.scm"))`, errs.ErrValidation},
		{"repeated key", `((entry . "systems/thinkpad.scm") (entry . "systems/thinkpad.scm"))`, errs.ErrValidation},
		{"missing entry", `((entry . "systems/absent.scm"))`, errs.ErrNotFound},
		{"missing home entry", `((entry . "systems/thinkpad.scm") (home-entry . "home/absent.scm"))`, errs.ErrNotFound},
		{"missing load path", `((entry . "systems/thinkpad.scm") (load-paths "absent"))`, errs.ErrNotFound},
		{"load path is a file", `((entry . "systems/thinkpad.scm") (load-paths "modules/a.scm"))`, errs.ErrValidation},
		{"dot in the wrong place", `((entry . "systems/thinkpad.scm") (load-paths . "modules" "modules"))`, errs.ErrValidation},
		{"host without name", `((hosts ((entry . "systems/thinkpad.scm"))))`, errs.ErrValidation},
		{"host without entry", `((hosts ((name . "a"))))`, errs.ErrValidation},
		{"repeated host", `((hosts ((name . "a") (entry . "systems/thinkpad.scm"))
                                   ((name . "a") (entry . "systems/desktop.scm"))))`, errs.ErrValidation},
		{"unknown host key", `((hosts ((name . "a") (entry . "systems/thinkpad.scm") (kernel . "x"))))`, errs.ErrValidation},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			if _, err := Open(manifestRepo(t, tc.manifest)); !errors.Is(err, tc.want) {
				t.Fatalf("err = %v, want %v", err, tc.want)
			}
		})
	}
}

// TestOpenManifestRejectsEscapes checks that no declared path may leave the
// repository, neither lexically nor through a symlink.
func TestOpenManifestRejectsEscapes(t *testing.T) {
	tests := []struct {
		name     string
		manifest string
		link     func(t *testing.T, root, outside string)
		want     error
	}{
		{
			name:     "entry climbs out",
			manifest: `((entry . "../outside/entry.scm"))`,
			want:     errs.ErrValidation,
		},
		{
			name:     "entry is absolute",
			manifest: `((entry . "/etc/passwd"))`,
			want:     errs.ErrValidation,
		},
		{
			name:     "entry symlinks out",
			manifest: `((entry . "entry.scm"))`,
			link: func(t *testing.T, root, outside string) {
				linkInto(t, filepath.Join(outside, "entry.scm"), filepath.Join(root, "entry.scm"))
			},
			want: errs.ErrValidation,
		},
		{
			name:     "load path climbs out",
			manifest: `((entry . "config.scm") (load-paths ".." "modules"))`,
			want:     errs.ErrValidation,
		},
		{
			name:     "load path symlinks out",
			manifest: `((entry . "config.scm") (load-paths "mod"))`,
			link: func(t *testing.T, root, outside string) {
				linkInto(t, filepath.Join(outside, "modules"), filepath.Join(root, "mod"))
			},
			want: errs.ErrValidation,
		},
		{
			name:     "channels climbs out",
			manifest: `((entry . "config.scm") (channels . "../outside/channels.scm"))`,
			want:     errs.ErrValidation,
		},
		{
			name:     "host entry climbs out",
			manifest: `((hosts ((name . "a") (entry . "../outside/entry.scm"))))`,
			want:     errs.ErrValidation,
		},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			root := writeRepoFiles(t, map[string]string{"config.scm": ";;\n"})
			outside := filepath.Join(filepath.Dir(root), "outside")
			if err := os.MkdirAll(filepath.Join(outside, "modules"), 0o755); err != nil {
				t.Fatal(err)
			}
			for _, name := range []string{"entry.scm", "channels.scm"} {
				if err := os.WriteFile(filepath.Join(outside, name), []byte(";;\n"), 0o644); err != nil {
					t.Fatal(err)
				}
			}
			if tc.link != nil {
				tc.link(t, root, outside)
			}
			if err := os.MkdirAll(filepath.Join(root, "guix-center"), 0o755); err != nil {
				t.Fatal(err)
			}
			if err := os.WriteFile(filepath.Join(root, "guix-center", "repo.scm"), []byte(tc.manifest+"\n"), 0o644); err != nil {
				t.Fatal(err)
			}
			if _, err := Open(root); !errors.Is(err, tc.want) {
				t.Fatalf("err = %v, want %v", err, tc.want)
			}
		})
	}
}

// linkInto makes link point at target, failing when the filesystem refuses.
func linkInto(t *testing.T, target, link string) {
	t.Helper()
	if err := os.Symlink(target, link); err != nil {
		t.Fatal(err)
	}
}
