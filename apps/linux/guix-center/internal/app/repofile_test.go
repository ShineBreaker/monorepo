// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package app

import (
	"bytes"
	"crypto/sha256"
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

// writeRepoFile 往测试仓库里写一个文件并设定位。
func writeRepoFile(t *testing.T, root, rel, text string, perm os.FileMode) {
	t.Helper()
	path := filepath.Join(root, rel)
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(text), perm); err != nil {
		t.Fatal(err)
	}
	if err := os.Chmod(path, perm); err != nil {
		t.Fatal(err)
	}
}

// TestRefreshFilesListings 覆盖一次遍历出的两份清单：.scm/.lock 清单排除
// tmp/ 与隐藏目录，可编辑文件清单收录脚本、规则、dotfiles 与隐藏目录里的
// 文本，跳过 .git、二进制、超大文件与符号链接。
func TestRefreshFilesListings(t *testing.T) {
	root := writeFixture(t)
	writeRepoFile(t, root, "tmp/config.scm", "(define %tmp 1)\n", 0o644)
	writeRepoFile(t, root, "tmp/home.scm", "(define %tmp-home 1)\n", 0o644)
	writeRepoFile(t, root, "files/scripts/demo.sh", "#!/bin/sh\necho demo\n", 0o755)
	writeRepoFile(t, root, "files/rules/90-demo.rules", "KERNEL==\"demo\", MODE=\"0600\"\n", 0o644)
	writeRepoFile(t, root, "dotfiles/.config/demo/conf", "key=value\n", 0o644)
	writeRepoFile(t, root, ".config/demo/config.scm", "(define %hidden 1)\n", 0o644)
	writeRepoFile(t, root, ".config/demo/app.toml", "[demo]\nkey=1\n", 0o644)
	writeRepoFile(t, root, "files/blob.bin", "\x00\x01\x02binary", 0o644)
	writeRepoFile(t, root, "files/big.txt", strings.Repeat("a", maxRepoFileSize+1), 0o644)
	if err := os.Symlink("demo.sh", filepath.Join(root, "files/scripts/link.sh")); err != nil {
		t.Fatal(err)
	}

	a := New()
	a.settings.RepoPath = root
	if err := a.Open(root); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(a.WaitIdle)
	a.WaitIdle()

	sources := a.SourceFiles()
	for _, want := range []string{"config.scm", "channels.scm", "modules/packages/base.scm"} {
		if !slices.Contains(sources, want) {
			t.Errorf("SourceFiles 缺 %q: %v", want, sources)
		}
	}
	for _, banned := range []string{"tmp/config.scm", "tmp/home.scm", ".config/demo/config.scm"} {
		if slices.Contains(sources, banned) {
			t.Errorf("SourceFiles 不该收录 %q: %v", banned, sources)
		}
	}

	repoFiles := a.RepoFiles()
	for _, want := range []string{
		"config.scm",
		"files/scripts/demo.sh",
		"files/rules/90-demo.rules",
		"dotfiles/.config/demo/conf",
		".config/demo/config.scm",
		".config/demo/app.toml",
	} {
		if !slices.Contains(repoFiles, want) {
			t.Errorf("RepoFiles 缺 %q: %v", want, repoFiles)
		}
	}
	for _, banned := range []string{
		"tmp/config.scm",
		"tmp/home.scm",
		"files/blob.bin",
		"files/big.txt",
		"files/scripts/link.sh",
		".git/config",
	} {
		if slices.Contains(repoFiles, banned) {
			t.Errorf("RepoFiles 不该收录 %q: %v", banned, repoFiles)
		}
	}
}

// TestReadRepoFile 覆盖任意仓库文本文件的读取：内容、sha256、执行位，以及
// 二进制、超大、目录、.git、越界与不存在的拒绝。
func TestReadRepoFile(t *testing.T) {
	a, root := openFixture(t)
	script := "#!/bin/sh\necho hi\n"
	writeRepoFile(t, root, "files/scripts/demo.sh", script, 0o755)
	writeRepoFile(t, root, "notes.txt", "hello\n", 0o644)
	writeRepoFile(t, root, "files/blob.bin", "\x00\x01binary", 0o644)
	writeRepoFile(t, root, "files/latin1.txt", "\xff\xfea", 0o644)
	writeRepoFile(t, root, "files/big.txt", strings.Repeat("a", maxRepoFileSize+1), 0o644)

	got, err := a.ReadRepoFile("files/scripts/demo.sh")
	if err != nil {
		t.Fatalf("ReadRepoFile: %v", err)
	}
	if string(got.Data) != script || got.Path != "files/scripts/demo.sh" {
		t.Errorf("内容 = %q, path = %q", got.Data, got.Path)
	}
	if got.SHA256 != sha256.Sum256([]byte(script)) {
		t.Errorf("SHA256 = %x", got.SHA256)
	}
	if !got.Executable {
		t.Error("脚本应标记为可执行")
	}
	plain, err := a.ReadRepoFile("notes.txt")
	if err != nil || plain.Executable {
		t.Errorf("普通文件 = %+v, %v", plain, err)
	}

	tests := []struct {
		name string
		path string
		want error
	}{
		{"二进制", "files/blob.bin", errs.ErrUnsupportedShape},
		{"非 UTF-8", "files/latin1.txt", errs.ErrUnsupportedShape},
		{"超大", "files/big.txt", errs.ErrUnsupportedShape},
		{"目录", "modules", errs.ErrUnsupportedShape},
		{".git", ".git/config", errs.ErrValidation},
		{".git 子路径", "objects/.git", errs.ErrValidation},
		{"父目录", "../config.scm", errs.ErrValidation},
		{"绝对路径", "/etc/passwd", errs.ErrValidation},
		{"空路径", "", errs.ErrValidation},
		{"不存在", "files/nope.sh", fs.ErrNotExist},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			if _, err := a.ReadRepoFile(tt.path); !errors.Is(err, tt.want) {
				t.Errorf("ReadRepoFile(%q) = %v, want %v", tt.path, err, tt.want)
			}
		})
	}
	closed := New()
	if _, err := closed.ReadRepoFile("config.scm"); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("未打开仓库 = %v, want ErrNotFound", err)
	}
}

// TestWriteRepoFile 覆盖任意仓库文件的写入闭环：新建脚本带 +x 并入链、
// 已有文件保留执行位、sha256 冲突拦截、模型与清单刷新、路径校验。
func TestWriteRepoFile(t *testing.T) {
	a, root := openFixture(t)
	script := "files/scripts/demo.sh"
	v1 := []byte("#!/bin/sh\necho v1\n")
	if err := a.WriteRepoFile(script, v1, [32]byte{}, WriteFileOptions{Create: true, Executable: true, Summary: "新建脚本"}); err != nil {
		t.Fatalf("新建: %v", err)
	}
	info, err := os.Stat(filepath.Join(root, script))
	if err != nil {
		t.Fatal(err)
	}
	if perm := info.Mode().Perm(); perm != 0o755 {
		t.Errorf("新脚本权限 = %o, want 0755", perm)
	}
	content, err := a.ReadRepoFile(script)
	if err != nil {
		t.Fatal(err)
	}
	if !content.Executable || !bytes.Equal(content.Data, v1) {
		t.Errorf("读回 = %+v", content)
	}
	snaps, err := a.Snapshots()
	if err != nil {
		t.Fatal(err)
	}
	if len(snaps) != 2 || snaps[0].Subject != "新建脚本" || snaps[1].Subject != "初始状态" {
		t.Fatalf("快照链 = %+v, want 新建脚本 + 初始状态", snaps)
	}

	// 已有文件保留自己的执行位，即使调用方不再要求可执行。
	v2 := []byte("#!/bin/sh\necho v2\n")
	if err := a.WriteRepoFile(script, v2, content.SHA256, WriteFileOptions{Summary: "改脚本"}); err != nil {
		t.Fatalf("改写: %v", err)
	}
	info, err = os.Stat(filepath.Join(root, script))
	if err != nil {
		t.Fatal(err)
	}
	if perm := info.Mode().Perm(); perm != 0o755 {
		t.Errorf("改写后权限 = %o, want 0755", perm)
	}
	if after, err := a.Snapshots(); err != nil || len(after) != 3 || after[0].Subject != "改脚本" {
		t.Fatalf("改写后快照链 = %+v, %v", after, err)
	}

	// 外部修改：旧 sha256 被拒，盘上一个字节都没改。
	if err := a.WriteRepoFile(script, []byte("stale\n"), content.SHA256, WriteFileOptions{}); !errors.Is(err, errs.ErrChangedExternally) {
		t.Errorf("冲突 = %v, want ErrChangedExternally", err)
	}
	if onDisk, err := os.ReadFile(filepath.Join(root, script)); err != nil || !bytes.Equal(onDisk, v2) {
		t.Errorf("冲突后磁盘 = %q, %v", onDisk, err)
	}

	// 不存在且不允许创建。
	if err := a.WriteRepoFile("files/scripts/new.sh", []byte("x\n"), [32]byte{}, WriteFileOptions{}); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("不创建 = %v, want ErrNotFound", err)
	}

	// 写 .scm 后模型重建：字段值就是刚写入的那一版。
	entry, err := os.ReadFile(filepath.Join(root, "config.scm"))
	if err != nil {
		t.Fatal(err)
	}
	edited := bytes.Replace(entry, []byte(`"fixture"`), []byte(`"renamed"`), 1)
	if err := a.WriteRepoFile("config.scm", edited, sha256.Sum256(entry), WriteFileOptions{}); err != nil {
		t.Fatalf("写入口: %v", err)
	}
	if data := a.Model().Files["config.scm"].Data; !strings.Contains(string(data), `(host-name "renamed")`) {
		t.Errorf("模型没有重建: %s", data)
	}
	a.WaitIdle()
	if !slices.Contains(a.RepoFiles(), script) {
		t.Errorf("新脚本没有进 RepoFiles: %v", a.RepoFiles())
	}
	if snaps, err := a.Snapshots(); err != nil || snaps[0].Subject != "编辑文件 config.scm" {
		t.Errorf("入口写入快照 = %+v, %v", snaps, err)
	}

	for _, bad := range []string{"", ".", ".git/config", "../outside.sh", "/etc/passwd", "a/../b"} {
		if err := a.WriteRepoFile(bad, []byte("x\n"), [32]byte{}, WriteFileOptions{Create: true}); !errors.Is(err, errs.ErrValidation) {
			t.Errorf("WriteRepoFile(%q) = %v, want ErrValidation", bad, err)
		}
	}
	closed := New()
	if err := closed.WriteRepoFile("x.sh", []byte("x\n"), [32]byte{}, WriteFileOptions{Create: true}); !errors.Is(err, errs.ErrNotFound) {
		t.Errorf("未打开仓库 = %v, want ErrNotFound", err)
	}
}
