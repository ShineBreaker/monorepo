// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package bundle

import (
	"os"
	"strings"
	"testing"
)

// treeReader 把 map 包装成 ExpandTree 的读取器：缺失报 ErrNotExist。
func treeReader(files map[string]string) func(string) ([]byte, error) {
	return func(path string) ([]byte, error) {
		if data, ok := files[filepath_slashclean(path)]; ok {
			return []byte(data), nil
		}
		return nil, &os.PathError{Op: "open", Path: path, Err: os.ErrNotExist}
	}
}

func filepath_slashclean(p string) string { return strings.TrimPrefix(p, "./") }

// TestExpandTreeNested 树内嵌套 load 的相对路径以加载者所在目录解析，
// 与磁盘展开同语义；重复 load 只展开一次内容但字节都出现。
func TestExpandTreeNested(t *testing.T) {
	files := map[string]string{
		"config.scm":        "(use-modules (gnu))\n(load \"lib/base.scm\")\n(define %x 1)\n%x\n",
		"lib/base.scm":      "(define %base 0)\n(load \"sub/extra.scm\")\n",
		"lib/sub/extra.scm": "(define %extra 2)\n",
	}
	res, err := ExpandTree("config.scm", treeReader(files))
	if err != nil {
		t.Fatal(err)
	}
	text := string(res.Bytes)
	if strings.Contains(text, "(load") {
		t.Fatalf("load 残留:\n%s", text)
	}
	for _, want := range []string{"(define %base 0)", "(define %extra 2)", "(define %x 1)"} {
		if !strings.Contains(text, want) {
			t.Fatalf("缺少 %s:\n%s", want, text)
		}
	}
	if len(res.Files) != 3 {
		t.Fatalf("files %v", res.Files)
	}
}

// TestExpandTreeMissing 缺失文件报 ErrNotFound，路径出现在错误里。
func TestExpandTreeMissing(t *testing.T) {
	files := map[string]string{
		"config.scm": "(load \"absent.scm\")\n",
	}
	_, err := ExpandTree("config.scm", treeReader(files))
	if err == nil || !strings.Contains(err.Error(), "absent.scm") {
		t.Fatalf("err %v", err)
	}
}

// TestExpandTreeCycle 树内循环 load 与磁盘模式一样报错。
func TestExpandTreeCycle(t *testing.T) {
	files := map[string]string{
		"a.scm": "(load \"b.scm\")\n",
		"b.scm": "(load \"a.scm\")\n",
	}
	_, err := ExpandTree("a.scm", treeReader(files))
	if err == nil || !strings.Contains(err.Error(), "循环") {
		t.Fatalf("err %v", err)
	}
}
