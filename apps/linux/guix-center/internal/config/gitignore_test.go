// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"os"
	"path/filepath"
	"testing"
)

const gitignoreMessage = "建议把 tmp/ 加入 .gitignore：bundle 产物写在这里"

// minimalRepo writes a repository with only config.scm.
func minimalRepo(t *testing.T) string {
	t.Helper()
	dir := t.TempDir()
	writeTestFile(t, filepath.Join(dir, "config.scm"), `(use-modules (gnu))
(define %system (operating-system (host-name "gitignore")))
%system
`)
	return dir
}

func gitignoreIssues(t *testing.T, m *Model) []Issue {
	t.Helper()
	var out []Issue
	for _, issue := range m.Issues {
		if issue.File == ".gitignore" {
			out = append(out, issue)
		}
	}
	return out
}

func TestGitignoreIssue(t *testing.T) {
	tests := []struct {
		name    string
		git     string // "dir", "file" or "" for no .git
		content string // .gitignore content, "" for no file
		write   bool
		want    bool
	}{
		{name: "not a git repository", want: false},
		{name: "missing .gitignore", git: "dir", want: true},
		{name: "worktree .git file", git: "file", want: true},
		{name: "tmp ignored", git: "dir", write: true, content: "tmp/\n", want: false},
		{name: "tmp ignored last line", git: "dir", write: true, content: "*.orig\ntmp/", want: false},
		{name: "tmp ignored with CRLF", git: "dir", write: true, content: "tmp/\r\n", want: false},
		{name: "tmp ignored with trailing blank", git: "dir", write: true, content: "tmp/  \n", want: false},
		{name: "commented out", git: "dir", write: true, content: "# tmp/\n", want: true},
		{name: "absolute path only", git: "dir", write: true, content: "/tmp/\n", want: true},
		{name: "other patterns", git: "dir", write: true, content: "result\ntmp/log\n", want: true},
	}
	for _, tc := range tests {
		t.Run(tc.name, func(t *testing.T) {
			dir := minimalRepo(t)
			switch tc.git {
			case "dir":
				if err := os.Mkdir(filepath.Join(dir, ".git"), 0o755); err != nil {
					t.Fatal(err)
				}
			case "file":
				writeTestFile(t, filepath.Join(dir, ".git"), "gitdir: ../main/.git/worktrees/x\n")
			}
			if tc.write {
				writeTestFile(t, filepath.Join(dir, ".gitignore"), tc.content)
			}
			m := mustLoad(t, dir)
			issues := gitignoreIssues(t, m)
			if !tc.want {
				if len(issues) != 0 {
					t.Fatalf("issues = %+v", issues)
				}
				return
			}
			if len(issues) != 1 {
				t.Fatalf("issues = %+v", issues)
			}
			if issues[0].Message != gitignoreMessage || issues[0].Line != 0 {
				t.Errorf("issue = %+v", issues[0])
			}
			// The model only advises: nothing is written to .gitignore.
			path := filepath.Join(dir, ".gitignore")
			if _, err := os.Stat(path); tc.write && err != nil {
				t.Errorf(".gitignore 被改动: %v", err)
			} else if !tc.write && err == nil {
				data, _ := os.ReadFile(path)
				t.Errorf("模型自动创建了 .gitignore: %q", data)
			}
		})
	}
}

// TestGitignoreIssueAfterReread checks the advice follows the file: it
// disappears once the user adds the line.
func TestGitignoreIssueAfterReread(t *testing.T) {
	dir := minimalRepo(t)
	if err := os.Mkdir(filepath.Join(dir, ".git"), 0o755); err != nil {
		t.Fatal(err)
	}
	m := mustLoad(t, dir)
	if len(gitignoreIssues(t, m)) != 1 {
		t.Fatalf("issues = %+v", m.Issues)
	}
	writeTestFile(t, filepath.Join(dir, ".gitignore"), "tmp/\n")
	if err := m.Reread(); err != nil {
		t.Fatal(err)
	}
	if len(gitignoreIssues(t, m)) != 0 {
		t.Fatalf("issues = %+v", m.Issues)
	}
}
