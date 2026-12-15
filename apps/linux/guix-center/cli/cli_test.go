// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package cli

import (
	"bytes"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/cmdline"
)

func TestUsageAndHelp(t *testing.T) {
	for _, tc := range []struct {
		name string
		args []string
		code int
		want []string
	}{
		{"no args is usage error", nil, 2, []string{"用法: guix-center"}},
		{"help exits zero", []string{"help"}, 0, []string{"rebuild", "update", "list"}},
		{"dash help exits zero", []string{"--help"}, 0, []string{"用法: guix-center"}},
		{"command help", []string{"help", "update"}, 0, []string{"-c", "--sub", "--dry-run"}},
		{"unknown help topic", []string{"help", "nosuch"}, 2, nil},
		{"subcommand inline help", []string{"rebuild", "--help"}, 0, []string{"--dry-run", "--repo"}},
	} {
		t.Run(tc.name, func(t *testing.T) {
			var out, errOut bytes.Buffer
			if code := Run(tc.args, &out, &errOut); code != tc.code {
				t.Fatalf("exit %d, want %d (stderr: %s)", code, tc.code, errOut.String())
			}
			text := out.String() + errOut.String()
			for _, want := range tc.want {
				if !strings.Contains(text, want) {
					t.Errorf("output missing %q:\n%s", want, text)
				}
			}
		})
	}
}

func TestUnknownOptionIsUsageError(t *testing.T) {
	var out, errOut bytes.Buffer
	code := Run([]string{"rebuild", "--wat"}, &out, &errOut)
	if code != 2 {
		t.Fatalf("exit %d, want 2", code)
	}
	if !strings.Contains(errOut.String(), "未知选项") {
		t.Fatalf("stderr should name the bad option: %s", errOut.String())
	}
}

func TestParseUpdateScope(t *testing.T) {
	for _, tc := range []struct {
		name    string
		args    []string
		wantErr bool
		check   func(t *testing.T, s updateScope)
	}{
		{"bare means both", nil, false, func(t *testing.T, s updateScope) {
			if !s.guix || !s.sub {
				t.Errorf("bare update should cover both sides: %+v", s)
			}
		}},
		{"guix only", []string{"--guix"}, false, func(t *testing.T, s updateScope) {
			if !s.guix || s.sub {
				t.Errorf("%+v", s)
			}
		}},
		{"channel needs guix", []string{"-c", "nonguix"}, true, nil},
		{"commit needs channel", []string{"--guix", "-C", "abc"}, true, nil},
		{"pin shape", []string{"--guix", "-c", "nonguix", "-C", "abc123"}, false, func(t *testing.T, s updateScope) {
			if len(s.channels) != 1 || s.channels[0] != "nonguix" || s.commit != "abc123" {
				t.Errorf("%+v", s)
			}
		}},
		{"repeated channels", []string{"--guix", "-c", "guix", "-c", "nonguix"}, false, func(t *testing.T, s updateScope) {
			if len(s.channels) != 2 || s.channels[0] != "guix" || s.channels[1] != "nonguix" {
				t.Errorf("%+v", s)
			}
		}},
		{"commit rejects multiple channels", []string{"--guix", "-c", "guix", "-c", "nonguix", "-C", "abc"}, true, nil},
		{"duplicate channels merge", []string{"--guix", "-c", "guix", "-c", "guix"}, false, func(t *testing.T, s updateScope) {
			if len(s.channels) != 1 {
				t.Errorf("%+v", s)
			}
		}},
		{"sub only", []string{"--sub"}, false, func(t *testing.T, s updateScope) {
			if s.guix || !s.sub {
				t.Errorf("%+v", s)
			}
		}},
	} {
		t.Run(tc.name, func(t *testing.T) {
			specs := findCommand("update").flags
			p, err := cmdline.ParseArgs(specs, tc.args)
			if err != nil {
				t.Fatal(err)
			}
			s, err := parseUpdateScope(p)
			if tc.wantErr {
				if err == nil {
					t.Fatal("expected usage error")
				}
				if !cmdline.IsUsage(err) {
					t.Fatalf("error should be a usage error: %v", err)
				}
				return
			}
			if err != nil {
				t.Fatal(err)
			}
			if tc.check != nil {
				tc.check(t, s)
			}
		})
	}
}

func TestLockCommitMessage(t *testing.T) {
	for _, tc := range []struct {
		scope updateScope
		want  string
	}{
		{updateScope{}, "build(channel.lock): bump channels"},
		{updateScope{channels: []string{"nonguix"}}, "build(channel.lock): bump nonguix"},
		{updateScope{channels: []string{"guix", "nonguix"}}, "build(channel.lock): bump guix, nonguix"},
		{updateScope{channels: []string{"guix"}, commit: "abcdef0123456789"}, "build(channel.lock): pin guix at abcdef01"},
	} {
		if got := lockCommitMessage(tc.scope); got != tc.want {
			t.Errorf("got %q, want %q", got, tc.want)
		}
	}
}

func TestJobEnvFilter(t *testing.T) {
	env := jobEnv([]string{
		"https_proxy=http://127.0.0.1:7890",
		"GIT_CONFIG_COUNT=1",
		"GIT_CONFIG_KEY_0=credential.helper",
		"PATH=/usr/bin",
		"HOME=/home/x",
	})
	text := strings.Join(env, "\n")
	if !strings.Contains(text, "https_proxy=http://127.0.0.1:7890") {
		t.Errorf("proxy should pass: %v", env)
	}
	if !strings.Contains(text, "GIT_CONFIG_COUNT=1") {
		t.Errorf("GIT_CONFIG_* should pass: %v", env)
	}
	if strings.Contains(text, "PATH=") || strings.Contains(text, "HOME=") {
		t.Errorf("unrelated variables must not pass: %v", env)
	}
}
