package app

import (
	"bytes"
	"errors"
	"os"
	"path/filepath"
	"testing"

	"github.com/shinebreaker/guix-center/internal/config"
	"github.com/shinebreaker/guix-center/internal/errs"
)

func TestCollectionEditRealRepo(t *testing.T) {
	a, dst := openRealRepoCopy(t)
	defer a.WaitIdle()
	var target, path, first string
	for _, c := range a.Model().Collections {
		if c.Kind == config.Strings && len(c.Items) >= 3 {
			target, path, first = c.ID, filepath.Join(dst, c.File), c.Items[0].Value
			break
		}
	}
	if target == "" {
		t.Skip("没有 strings 集合")
	}
	read := func() []byte {
		t.Helper()
		data, err := os.ReadFile(path)
		if err != nil {
			t.Fatal(err)
		}
		return data
	}
	before := read()
	if err := a.CollectionSetItem(target, 0, first+"-x"); err != nil {
		t.Fatalf("改写失败: %v", err)
	}
	if bytes.Equal(before, read()) {
		t.Fatal("写入后目标文件没有变化")
	}
	if err := a.CollectionSetItem(target, 0, first); err != nil {
		t.Fatalf("写回失败: %v", err)
	}
	if !bytes.Equal(before, read()) {
		t.Fatal("往返写字节不一致")
	}
	if err := a.CollectionMoveItem(target, 1, 0); err != nil {
		if errors.Is(err, errs.ErrUnsupportedShape) && bytes.Equal(before, read()) {
			return
		}
		t.Fatal(err)
	}
	if err := a.CollectionMoveItem(target, 0, 1); err != nil {
		t.Fatalf("换回失败: %v", err)
	}
	if !bytes.Equal(before, read()) {
		t.Fatal("排序往返字节不一致")
	}
}
