// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package config

import "testing"

func mustLoad(t *testing.T, dir string) *Model {
	t.Helper()
	repo, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	m, err := Load(repo)
	if err != nil {
		t.Fatal(err)
	}
	return m
}
