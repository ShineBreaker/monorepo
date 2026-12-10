// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package deploy

import (
	"archive/tar"
	"bytes"
	"cmp"
	"context"
	"fmt"
	"io"
	"math"
	"os"
	"path"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/shinebreaker/guix-center/internal/bundle"
	"github.com/shinebreaker/guix-center/internal/errs"
)

// 本文件是待应用对比的基线解析：世代只保存入口文件，展开后的部署时
// 配置只能从 git 对象库还原。解析按时间序——部署完成的瞬间的配置
// 是当时受管文件树的快照，只有早于世代创建时间的快照链 commit 与
// 用户提交可能是部署的来源；部署时记入快照链的标记是唯一精确的
// 记录。都不命中时返回空树，调用方退回入口级对比。

// deployedMark 是部署基线快照在链上的标记前缀，按层区分。
const deployedMark = "部署基线: "

// MarkDeployed 是写入快照链的部署基线信息。
func MarkDeployed(layer string) string { return deployedMark + layer }

// treeFileSet 把一个 git commit 的受管文件树读进内存。tar 流里的
// 目录项与符号链接跳过；快照链的树只含普通文件，用户提交的树里
// 可能有链接，它们不参与 load 展开。
func treeFileSet(g Git, ctx context.Context, commit string) (map[string][]byte, error) {
	out, err := g.run(ctx, nil, "archive", "--format=tar", commit)
	if err != nil {
		return nil, err
	}
	files := map[string][]byte{}
	tr := tar.NewReader(bytes.NewReader(out))
	for {
		hdr, err := tr.Next()
		if err == io.EOF {
			break
		}
		if err != nil {
			return nil, fmt.Errorf("读取 %s 的树: %w", commit, err)
		}
		if hdr.Typeflag != tar.TypeReg {
			continue
		}
		data, err := io.ReadAll(io.LimitReader(tr, 16<<20))
		if err != nil {
			return nil, err
		}
		files[path.Clean(hdr.Name)] = data
	}
	return files, nil
}

// treeReader 把文件集适配成 bundle.ExpandTree 的读取签名。
func treeReader(files map[string][]byte) func(string) ([]byte, error) {
	return func(name string) ([]byte, error) {
		if data, ok := files[path.Clean(strings.TrimPrefix(name, "./"))]; ok {
			return data, nil
		}
		return nil, &os.PathError{Op: "open", Path: name, Err: os.ErrNotExist}
	}
}

// readTreeFile 读一个 commit 里单个文件的字节；文件不存在时报告空。
func readTreeFile(g Git, ctx context.Context, commit, name string) ([]byte, error) {
	out, err := g.run(ctx, nil, "cat-file", "blob", commit+":"+name)
	if err != nil {
		return nil, err
	}
	return out, nil
}

// entryBytes 宽容地读 entry：缺失按无内容处理，因为扫描遇到的是
// 入口文件改名或尚未引入的提交。
func entryBytes(g Git, ctx context.Context, commit, entry string) []byte {
	data, err := readTreeFile(g, ctx, commit, entry)
	if err != nil {
		return nil
	}
	return data
}

// ResolveBaseline 在 git 对象库里找部署时配置所在的树：世代保存的
// 入口文件（generationBytes）与候选树里同路径文件逐字节比对，候选
// 按时间从新到旧扫描，且必须早于世代创建时间——部署完成的瞬间的
// 配置是当时工作树的快照，晚于部署的快照与提交都不能是部署的来源。
// 部署时记入快照链的标记绕过字节匹配：它直接记录部署的树。返回的
// 树喂给 bundle.ExpandTree；第二个返回值说明基线来源
// （deployed/history/commit），空串即没有可用基线。
func ResolveBaseline(g Git, ctx context.Context, entry, layer string, generationBytes []byte, deployedAt time.Time) (map[string][]byte, string, error) {
	if len(generationBytes) == 0 {
		return nil, "", nil
	}
	entry = path.Clean(strings.TrimPrefix(entry, "./"))
	if commit, ok := findDeployedMark(g, ctx, layer, generationBytes, entry, deployedAt); ok {
		files, err := treeFileSet(g, ctx, commit)
		return files, "deployed", err
	}
	commit, ok := scanTimeOrdered(g, ctx, entry, generationBytes, deployedAt)
	if !ok {
		return nil, "", nil
	}
	files, err := treeFileSet(g, ctx, commit)
	if err != nil {
		return nil, "", err
	}
	if strings.HasPrefix(commit, "history:") {
		return files, "history", nil
	}
	return files, "commit", nil
}

// scanTimeOrdered 沿快照链与用户分支按时间从新到旧扫描，取第一个
// 早于部署时间且入口字节匹配的 commit。快照链在先：它是受管文件
// 集的完整快照，模块状态可信；用户提交在后，入口相同而模块已变的
// 提交无法区分，这是只有部署标记能消除的歧义。命中历史链的 commit
// 以 history: 前缀返回，调用方区分来源。
func scanTimeOrdered(g Git, ctx context.Context, entry string, generationBytes []byte, deployedAt time.Time) (string, bool) {
	type candidate struct {
		hash    string
		ctime   int64
		history bool
	}
	scan := func(rev string, n int, history bool) []candidate {
		out, err := g.run(ctx, nil, "log", "--format=%H%x00%ct%x00", "-n", fmt.Sprint(n), rev)
		if err != nil {
			return nil
		}
		parts := strings.Split(string(out), "\x00")
		var found []candidate
		for i := 0; i+2 < len(parts); i += 3 {
			ctime, _ := strconv.ParseInt(strings.TrimSpace(parts[i+1]), 10, 64)
			found = append(found, candidate{strings.TrimSpace(parts[i]), ctime, history})
		}
		return found
	}
	var all []candidate
	if tip, err := readHistoryTip(g, ctx); err == nil && tip != "" {
		all = scan(tip, 50, true)
	}
	all = append(all, scan("HEAD", 100, false)...)
	// 时间在前的候选优先；平手时历史链先于用户分支。
	slices.SortStableFunc(all, func(x, y candidate) int {
		if x.ctime != y.ctime {
			return cmp.Compare(y.ctime, x.ctime)
		}
		if x.history != y.history {
			if x.history {
				return -1
			}
			return 1
		}
		return 0
	})
	cutoff := deployedAt.Unix()
	if deployedAt.IsZero() {
		cutoff = math.MaxInt64
	}
	for _, c := range all {
		if c.ctime > cutoff {
			continue
		}
		if bytes.Equal(entryBytes(g, ctx, c.hash, entry), generationBytes) {
			if c.history {
				return "history:" + c.hash, true
			}
			return c.hash, true
		}
	}
	return "", false
}

// findDeployedMark 沿快照链从新到旧找本层第一个部署标记：字节相符
// 取最近一个；字节都不符（回滚到了某次部署之前的世代）取第一个
// 早于世代创建时间的标记，那次部署的树就是世代内容的唯一可信记录。
func findDeployedMark(g Git, ctx context.Context, layer string, generationBytes []byte, entry string, deployedAt time.Time) (string, bool) {
	tip, err := readHistoryTip(g, ctx)
	if err != nil || tip == "" {
		return "", false
	}
	out, err := g.run(ctx, nil, "log", "--format=%H%x00%ct%x00%B%x00", "-n", "50", tip)
	if err != nil {
		return "", false
	}
	want := deployedMark + layer
	type mark struct {
		hash  string
		ctime int64
	}
	var marks []mark
	parts := strings.Split(string(out), "\x00")
	for i := 0; i+3 < len(parts); i += 4 {
		body := parts[i+2]
		for line := range strings.Lines(body) {
			if strings.TrimSpace(line) == want {
				ctime, _ := strconv.ParseInt(strings.TrimSpace(parts[i+1]), 10, 64)
				marks = append(marks, mark{strings.TrimSpace(parts[i]), ctime})
				break
			}
		}
	}
	for _, m := range marks {
		if bytes.Equal(entryBytes(g, ctx, m.hash, entry), generationBytes) {
			return m.hash, true
		}
	}
	if !deployedAt.IsZero() {
		cutoff := deployedAt.Unix()
		for _, m := range marks {
			if m.ctime <= cutoff {
				return m.hash, true
			}
		}
	}
	return "", false
}

// ExpandBaseline 把解析出的树展开为部署时配置的单文件文本。树为空
// 或展开失败时调用方退回入口级对比。
func ExpandBaseline(files map[string][]byte, entry string) ([]byte, error) {
	if files == nil {
		return nil, fmt.Errorf("没有基线树: %w", errs.ErrNotFound)
	}
	res, err := bundle.ExpandTree(entry, treeReader(files))
	if err != nil {
		return nil, err
	}
	return res.Bytes, nil
}
