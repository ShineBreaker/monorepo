// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package guixdoc

import (
	"bytes"
	"compress/gzip"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// node is one node of a fixture manual.
type fixtureNode struct {
	name string
	next string
	prev string
	up   string
	body string
}

// infoFile renders a manual into the Info text format: a preamble
// (copied into every part, like makeinfo does), the node separator and
// the header line before every node. When split is positive, the nodes
// after the first are written into the part files named there.
func infoFile(manual, lang string, nodes []fixtureNode, splitParts bool) (main string, parts map[string]string) {
	base := baseName(manual, lang)
	preamble := "This is " + base + ", produced by makeinfo version 6.8 from test.\n\n" +
		"Copyright text.\n\n"
	render := func(n fixtureNode) string {
		var hdr strings.Builder
		hdr.WriteString("\x1f\nFile: " + base + ",  Node: " + n.name)
		if n.next != "" {
			hdr.WriteString(",  Next: " + n.next)
		}
		if n.prev != "" {
			hdr.WriteString(",  Prev: " + n.prev)
		}
		if n.up != "" {
			hdr.WriteString(",  Up: " + n.up)
		}
		hdr.WriteString("\n")
		return hdr.String() + n.body
	}

	parts = map[string]string{}
	main = preamble + render(nodes[0])
	if splitParts && len(nodes) > 1 {
		split := len(nodes) / 2
		if split < 1 {
			split = 1
		}
		var partA, partB strings.Builder
		partA.WriteString(preamble)
		partB.WriteString(preamble)
		for i, n := range nodes[1:] {
			if i < split {
				partA.WriteString(render(n))
			} else {
				partB.WriteString(render(n))
			}
		}
		part1 := base + "-1"
		part2 := base + "-2"
		parts[part1] = partA.String()
		parts[part2] = partB.String()
		// The indirect offsets are informative; the parser scans
		// separators, so approximate values are fine.
		main += "\x1f\nIndirect:\n" +
			part1 + ": " + fmt.Sprint(len(preamble)) + "\n" +
			part2 + ": " + fmt.Sprint(len(preamble)*2) + "\n" +
			"\x1f\nTag Table:\n(Indirect)\nNode: Top\x7f" + fmt.Sprint(len(preamble)) + "\n\x1f\nEnd Tag Table\n"
	} else {
		// Single-file manual: every node lives in the main file,
		// the tag table sits at its end like makeinfo emits it.
		var body strings.Builder
		body.WriteString(main)
		for _, n := range nodes[1:] {
			body.WriteString(render(n))
		}
		main = body.String()
		main += "\x1f\nTag Table:\nNode: Top\x7f" + fmt.Sprint(len(preamble)) + "\n\x1f\nEnd Tag Table\n"
	}
	return main, parts
}

// writeInfoSet installs one manual into dir, compressing when gz is
// true and splitting into parts when split is true.
func writeInfoSet(t *testing.T, dir, manual, lang string, gz, split bool, nodes []fixtureNode) {
	t.Helper()
	main, parts := infoFile(manual, lang, nodes, split)
	write := func(name, content string) {
		t.Helper()
		path := filepath.Join(dir, name)
		data := []byte(content)
		if gz {
			var buf bytes.Buffer
			w := gzip.NewWriter(&buf)
			if _, err := w.Write([]byte(content)); err != nil {
				t.Fatal(err)
			}
			if err := w.Close(); err != nil {
				t.Fatal(err)
			}
			data = buf.Bytes()
			path += ".gz"
		}
		if err := os.WriteFile(path, data, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write(baseName(manual, lang), main)
	for name, content := range parts {
		write(name, content)
	}
}

// enFixture is a small English guix manual: a chapter with children, a
// services node with definitions and cross references, and both
// indices.
func enFixture() []fixtureNode {
	return []fixtureNode{
		{
			name: "Top", next: "Introduction", up: "(dir)",
			body: "\nGNU Guix\n********\n\nThis document describes GNU Guix, a functional package manager.\n\n" +
				"* Menu:\n\n" +
				"* Introduction::                What is Guix about?\n" +
				"* System Configuration::        Configuring the operating system.\n" +
				"* Concept Index::               Concepts.\n" +
				"* Programming Index::           Data types, functions, and variables.\n\n" +
				" — The Detailed Node Listing —\n\n" +
				"Introduction\n\n" +
				"* History::                     How it started.\n\n",
		},
		{
			name: "Introduction", prev: "Top", next: "System Configuration", up: "Top",
			body: "\n1 Introduction\n**************\n\n" +
				"Guix is a package manager.  It supports *note transactional upgrades: Features.\n" +
				"and reproducible builds; see *note Features:: for details.  The\n" +
				"configuration uses the `operating-system' record and the\n" +
				"‘guix system’ command.\n\n" +
				"* Menu:\n\n" +
				"* Features::                    What makes it special.\n\n",
		},
		{
			name: "Features", up: "Introduction",
			body: "\n1.1 Features\n==============\n\nTransactions and rollbacks.\n",
		},
		{
			name: "System Configuration", prev: "Introduction", next: "Networking Services", up: "Top",
			body: "\n11 System Configuration\n***********************\n\n" +
				"The whole system is declared in one place.\n\n" +
				"* Menu:\n\n" +
				"* Using the Configuration System::  Customizing your GNU system.\n" +
				"* Services::                    Specifying system services.\n\n",
		},
		{
			name: "Using the Configuration System", up: "System Configuration",
			body: "\n11.2 Using the Configuration System\n===================================\n\n" +
				"The configuration is an operating-system declaration:\n\n" +
				"     (operating-system\n" +
				"       (host-name \"komputilo\")\n" +
				"       (services %base-services))\n\n" +
				"Run this to instantiate it:\n\n" +
				"     guix system reconfigure config.scm\n\n",
		},
		{
			name: "Services", up: "System Configuration",
			body: "\n11.10 Services\n==============\n\n" +
				"* Menu:\n\n" +
				"* Networking Services::         Network setup.\n" +
				"* Printing Services::           Printer setup.\n\n",
		},
		{
			name: "Printing Services", up: "Services",
			body: "\n11.10.5 Printing Services\n-------------------------\n\nCUPS and friends.\n",
		},
		{
			name: "Networking Services", prev: "System Configuration", up: "Services",
			body: "\n11.10.4 Networking Services\n---------------------------\n\n" +
				"The `(gnu services networking)' module provides these services.\n\n" +
				" -- Variable: openssh-service-type\n" +
				"     This is the type for the OpenSSH secure shell daemon, ‘sshd’.\n" +
				"     Its value must be an ‘openssh-configuration’ record as in this\n" +
				"     example:\n\n" +
				"          (service openssh-service-type\n" +
				"                   (openssh-configuration\n" +
				"                     (x11-forwarding? #t)))\n\n" +
				" -- Data Type: openssh-configuration\n" +
				"     This is the configuration record for OpenSSH.\n\n" +
				"     ‘port-number’ (default: ‘22’)\n" +
				"          TCP port on which ‘sshd’ listens for incoming connections.\n\n" +
				"     ‘x11-forwarding?’ (default: ‘#f’)\n" +
				"          When true, forwarding of X11 connections is enabled.\n" +
				"          See *note ‘make-inetd-constructor’: (shepherd)Service De- and\n" +
				"          Constructors. for the inetd integration.\n\n" +
				" -- Scheme Procedure: extra-special-file file target\n" +
				"     Use TARGET as the “special file” FILE.\n\n",
		},
		{
			name: "Concept Index", up: "Top",
			body: "\nConcept Index\n*************\n\n\x00\x08[index\x00\x08]\n* Menu:\n\n" +
				"* openssh:                             Networking Services.\n" +
				"                                                             (line    4)\n" +
				"* rollback:                            Introduction.      (line    2)\n" +
				"* transactional upgrades:              Introduction.      (line    1)\n\n",
		},
		{
			name: "Programming Index", up: "Top",
			body: "\nProgramming Index\n*****************\n\n\x00\x08[index\x00\x08]\n* Menu:\n\n" +
				"* %base-services:                      Networking Services.\n" +
				"                                                             (line   16)\n" +
				"* extra-special-file:                  Networking Services.  (line   32)\n" +
				"* openssh-configuration:               Networking Services.  (line   12)\n" +
				"* openssh-service-type:                Networking Services.  (line    4)\n\n",
		},
	}
}

// zhFixture is the translated counterpart. Nodes are translated except
// "Networking Services" (untranslated nodes keep their English name,
// exercising exact matching), "Services" maps by index-symbol voting
// and "Using the Configuration System" has no translation at all.
func zhFixture() []fixtureNode {
	return []fixtureNode{
		{
			name: "Top", next: "简介", up: "(dir)",
			body: "\nGNU Guix\n********\n\n这份文档介绍 GNU Guix，一个函数式包管理器。\n\n" +
				"* Menu:\n\n" +
				"* 简介::                        Guix 是什么？\n" +
				"* 系统配置::                    配置操作系统。\n" +
				"* 概念索引::                    概念。\n" +
				"* 编程索引::                    数据类型、函数和变量。\n\n" +
				" －－－详细的章节列表－－－\n\n" +
				"简介\n\n" +
				"* 历史::                        如何开始。\n\n",
		},
		{
			name: "简介", prev: "Top", next: "系统配置", up: "Top",
			body: "\n1 简介\n******\n\n" +
				"Guix 是一个包管理器。它支持事务式升级和可复现构建。配置使用\n" +
				"‘operating-system’ 记录和 ‘guix system’ 命令。\n\n" +
				"* Menu:\n\n" +
				"* 特性::                        特别之处。\n\n",
		},
		{
			name: "特性", up: "简介",
			body: "\n1.1 特性\n========\n\n事务与回滚。\n",
		},
		{
			name: "系统配置", prev: "简介", next: "Networking Services", up: "Top",
			body: "\n11 系统配置\n***********\n\n" +
				"整个系统在一处声明。\n\n" +
				"* Menu:\n\n" +
				"* 服务::                        指定系统服务。\n\n",
		},
		{
			name: "服务", up: "系统配置",
			body: "\n11.10 服务\n==========\n\n" +
				"* Menu:\n\n" +
				"* Networking Services::         网络设置。\n" +
				"* Printing Services::           打印机设置。\n\n",
		},
		{
			name: "Printing Services", up: "服务",
			body: "\n11.10.5 Printing Services\n-------------------------\n\nCUPS 和朋友们。\n",
		},
		{
			name: "Networking Services", prev: "系统配置", up: "服务",
			body: "\n11.10.4 Networking Services\n---------------------------\n\n" +
				"‘(gnu services networking)’ 模块提供这些服务。\n\n" +
				" -- Variable: openssh-service-type\n" +
				"     这是 OpenSSH 安全 Shell 守护进程 ‘sshd’ 的类型。它的值必须是\n" +
				"     ‘openssh-configuration’ 记录，如这个例子：\n\n" +
				"          (service openssh-service-type\n" +
				"                   (openssh-configuration\n" +
				"                     (x11-forwarding? #t)))\n\n" +
				" -- Data Type: openssh-configuration\n" +
				"     这是 OpenSSH 的配置记录。\n\n" +
				"     ‘port-number’ (default: ‘22’)\n" +
				"          ‘sshd’ 监听的 TCP 端口。\n\n",
		},
		{
			name: "概念索引", up: "Top",
			body: "\n概念索引\n********\n\n\x00\x08[index\x00\x08]\n* Menu:\n\n" +
				"* openssh:                             Networking Services.\n" +
				"                                                             (line    4)\n" +
				"* 回滚:                                简介.              (line    2)\n\n",
		},
		{
			name: "编程索引", up: "Top",
			body: "\n编程索引\n********\n\n\x00\x08[index\x00\x08]\n* Menu:\n\n" +
				"* %base-services:                      Networking Services.\n" +
				"                                                             (line   16)\n" +
				"* openssh-configuration:               Networking Services.  (line   12)\n" +
				"* openssh-service-type:                Networking Services.  (line    4)\n\n",
		},
	}
}

// writeFixtures installs the English and Chinese manuals in dir, the
// English one gzipped and split into parts, the Chinese one plain and
// single-file.
func writeFixtures(t *testing.T, dir string) {
	t.Helper()
	writeInfoSet(t, dir, ManualGuix, LangEn, true, true, enFixture())
	writeInfoSet(t, dir, ManualGuix, LangZhCN, false, false, zhFixture())
}

// openFixture returns a library reading a fresh fixture directory.
func openFixture(t *testing.T) *Library {
	t.Helper()
	dir := t.TempDir()
	writeFixtures(t, dir)
	return Open(dir)
}
