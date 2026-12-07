// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package priv

import (
	"os"
	"path/filepath"
	"testing"
)

// store makes a temporary stand-in for /gnu/store with a guix binary and
// a lock file, and points the whitelist at it.
func store(t *testing.T) (string, string) {
	t.Helper()
	dir := t.TempDir()
	old := storeRoot
	storeRoot = dir + "/"
	t.Cleanup(func() { storeRoot = old })
	guix := filepath.Join(dir, "guix")
	if err := os.WriteFile(guix, []byte("#!/bin/sh\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	lock := filepath.Join(dir, "channel.lock")
	if err := os.WriteFile(lock, []byte("()"), 0o644); err != nil {
		t.Fatal(err)
	}
	return guix, lock
}

func TestWhitelist(t *testing.T) {
	guix, lock := store(t)
	cases := []struct {
		name string
		argv []string
		ok   bool
	}{
		{"empty", nil, false},
		{"reconfigure with lock", []string{guix, "time-machine", "-C", lock, "--", "system", "reconfigure", lock, "--no-kexec", "--fallback"}, true},
		{"reconfigure bare", []string{guix, "system", "reconfigure", lock}, true},
		{"build dry-run", []string{guix, "system", "build", lock, "--dry-run", "-d"}, true},
		{"init", []string{guix, "system", "init", lock, "/tmp"}, true},
		{"roll back", []string{guix, "system", "roll-back"}, true},
		{"switch to generation", []string{guix, "system", "switch-generation", "3"}, true},
		{"switch without a number", []string{guix, "system", "switch-generation"}, false},
		{"switch without a target", []string{guix, "system", "switch-generation", "0"}, false},
		{"switch multiple targets", []string{guix, "system", "switch-generation", "1,3"}, false},
		{"number with rollback", []string{guix, "system", "roll-back", "3"}, false},
		{"home runs as user", []string{guix, "home", "switch-generation", "3"}, false},
		{"delete generations", []string{guix, "system", "delete-generations", "30d"}, true},
		{"gc", []string{guix, "gc", "-F", "20G", "-d", "14d"}, true},
		{"locate update", []string{guix, "locate", "--update"}, true},
		{"locate update stats", []string{guix, "locate", "--update", "--stats"}, true},
		{"locate update short", []string{guix, "locate", "-u"}, true},
		{"locate without update", []string{guix, "locate"}, false},
		{"locate search refused", []string{guix, "locate", "--update", "bash"}, false},
		{"locate database refused", []string{guix, "locate", "--update", "--database=/tmp/db.sqlite"}, false},
		{"locate clear refused", []string{guix, "locate", "--update", "--clear"}, false},
		{"expression refused", []string{guix, "system", "reconfigure", "-e", "(@ (gnu) …)"}, false},
		{"expression refused before file", []string{guix, "system", "build", "--expression=(", lock}, false},
		{"guix shell refused", []string{guix, "shell", "python"}, false},
		{"relative program", []string{"guix", "gc"}, false},
		{"relative file", []string{guix, "system", "reconfigure", "config.scm"}, false},
		{"two files", []string{guix, "system", "build", lock, lock}, false},
		{"herd status", []string{guix, "-s", "/var/run/shepherd/socket", "status"}, false},           // not herd
		{"nft list", []string{guix, "-j", "list", "set", "inet", "filter", "trusted_ifaces"}, false}, // program base is guix
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			err := Request{Argv: tc.argv}.Validate()
			if tc.ok && err != nil {
				t.Fatalf("want allowed, got %v", err)
			}
			if !tc.ok && err == nil {
				t.Fatalf("want refused")
			}
		})
	}
}

// guix is one self-contained file at the store root, named after the
// store hash, so the whitelist has to read it as guix and nothing else.
func TestWhitelistGuixCommand(t *testing.T) {
	dir := t.TempDir()
	old := storeRoot
	storeRoot = dir + "/"
	t.Cleanup(func() { storeRoot = old })
	const hash = "qylpgx874vmzzaqwcprdaakdk8sczzd5"
	command := filepath.Join(dir, hash+"-guix-command")
	if err := os.WriteFile(command, []byte("#!/bin/sh\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := (Request{Argv: []string{command, "gc", "--free-space"}}).Validate(); err != nil {
		t.Errorf("gc: want allowed, got %v", err)
	}
	if err := (Request{Argv: []string{command, "system", "roll-back"}}).Validate(); err != nil {
		t.Errorf("roll-back: want allowed, got %v", err)
	}
	refused := [][]string{
		{command, "shell", "python"},
		{command, "gc", "-e", "(begin)"},
	}
	for _, argv := range refused {
		if err := (Request{Argv: argv}).Validate(); err == nil {
			t.Errorf("%v: want refused", argv)
		}
	}
	// the same file name inside a store item is not a guix
	item := filepath.Join(dir, hash+"-guix", "bin", "guix-command")
	if err := os.MkdirAll(filepath.Dir(item), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(item, []byte("#!/bin/sh\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := (Request{Argv: []string{item, "gc"}}).Validate(); err == nil {
		t.Error("guix-command inside a store item: want refused")
	}
	// and neither a store file that only ends like it
	near := filepath.Join(dir, hash+"-not-guix-command")
	if err := os.WriteFile(near, []byte("#!/bin/sh\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := (Request{Argv: []string{near, "gc"}}).Validate(); err == nil {
		t.Error("not-guix-command: want refused")
	}
}

func TestWhitelistHerdAndNft(t *testing.T) {
	dir := t.TempDir()
	old := storeRoot
	storeRoot = dir + "/"
	t.Cleanup(func() { storeRoot = old })
	for _, name := range []string{"herd", "nft"} {
		if err := os.WriteFile(filepath.Join(dir, name), []byte("#!/bin/sh\n"), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	herd := filepath.Join(dir, "herd")
	nft := filepath.Join(dir, "nft")
	allowed := [][]string{
		{herd, "-s", "/var/run/shepherd/socket", "status"},
		{herd, "-s", "/var/run/shepherd/socket", "restart", "mihomo-daemon"},
		{nft, "-j", "list", "set", "inet", "filter", "trusted_ifaces"},
		{nft, "list", "ruleset"},
	}
	refused := [][]string{
		{herd, "-s", "/var/run/shepherd/socket", "load", "root", "x.scm"},
		{herd, "-s", "/var/run/shepherd/socket", "start", "foo;rm -rf /"},
		{nft, "add", "element", "inet", "filter", "trusted_ifaces", "{", "wlan0", "}"},
		{nft, "flush", "ruleset"},
		{nft, "-f", "/etc/nftables.conf"},
	}
	for _, argv := range allowed {
		if err := (Request{Argv: argv}).Validate(); err != nil {
			t.Errorf("%v: want allowed, got %v", argv, err)
		}
	}
	for _, argv := range refused {
		if err := (Request{Argv: argv}).Validate(); err == nil {
			t.Errorf("%v: want refused", argv)
		}
	}
}
