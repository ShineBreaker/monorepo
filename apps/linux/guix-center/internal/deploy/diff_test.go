// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package deploy

import (
	"bytes"
	"fmt"
	"math/rand"
	"os"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"testing"
)

func readTestFile(t *testing.T, name string) []byte {
	t.Helper()
	data, err := os.ReadFile(filepath.Join("testdata", "diff", name))
	if err != nil {
		t.Fatal(err)
	}
	return data
}

func TestDiffGolden(t *testing.T) {
	cases := []struct {
		name       string
		a, b       string
		context    int
		goldenFile string
	}{
		{"empty to text", "empty.txt", "text.txt", 3, "empty-to-text.golden"},
		{"text to empty", "text.txt", "empty.txt", 3, "text-to-empty.golden"},
		{"insert in the middle", "eight.txt", "eight-inserted.txt", 2, "insert-middle.golden"},
		{"two hunks", "blocks-a.txt", "blocks-b.txt", 1, "multi-hunk.golden"},
		{"last line without newline", "newline-a.txt", "newline-b.txt", 3, "no-newline.golden"},
		{"deleted last line without newline", "newline-c.txt", "newline-d.txt", 0, "no-newline-deleted.golden"},
		{"one line among context", "single-a.txt", "single-b.txt", 3, "single-line.golden"},
		{"no context splits hunks", "zero-a.txt", "zero-b.txt", 0, "zero-context.golden"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			a, b := readTestFile(t, tc.a), readTestFile(t, tc.b)
			want, err := os.ReadFile(filepath.Join("testdata", "diff", tc.goldenFile))
			if err != nil {
				t.Fatal(err)
			}
			got := Diff(a, b, tc.context)
			if got != string(want) {
				t.Fatalf("diff = \n%s\nwant \n%s", got, want)
			}
			verifyUnified(t, a, b, tc.context, got)
			back := applyDiff(t, a, got)
			if !bytes.Equal(back, b) {
				t.Fatalf("applying the diff gives\n%s\nwant\n%s", back, b)
			}
		})
	}
}

func TestDiffEqual(t *testing.T) {
	for _, tc := range []struct {
		name string
		a, b string
	}{
		{"both empty", "", ""},
		{"same text", "a\nb\n", "a\nb\n"},
		{"same without newline", "a\nb", "a\nb"},
		{"space and no newline", "a \nb", "a \nb"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			if got := Diff([]byte(tc.a), []byte(tc.b), 3); got != "" {
				t.Fatalf("diff = %q, want empty", got)
			}
		})
	}
}

// applyDiff turns a with the diff and returns the result, as patch would;
// it refuses a diff that does not apply at the position it names.
func applyDiff(t *testing.T, a []byte, d string) []byte {
	t.Helper()
	if d == "" {
		return a
	}
	la := splitLines(a)
	var out []string
	ai := 0
	for _, hunk := range parseHunks(t, d) {
		startA := hunk.aStart
		if hunk.aLen == 0 {
			startA++
		}
		for ai < startA-1 {
			out = append(out, la[ai])
			ai++
		}
		for _, l := range hunk.lines {
			switch l.kind {
			case ' ':
				if ai >= len(la) || la[ai] != l.text {
					t.Fatalf("context %q does not match %q", l.text, la[ai])
				}
				out = append(out, la[ai])
				ai++
			case '-':
				if ai >= len(la) || la[ai] != l.text {
					t.Fatalf("deletion %q does not match %q", l.text, la[ai])
				}
				ai++
			case '+':
				out = append(out, l.text)
			}
		}
	}
	out = append(out, la[ai:]...)
	return []byte(strings.Join(out, ""))
}

type hunkLine struct {
	kind byte
	text string
}

type hunk struct {
	aStart, aLen, bStart, bLen int
	lines                      []hunkLine
}

var hunkHeader = regexp.MustCompile(`^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@$`)

// parseHunks reads the printed diff, so that the tests check the text
// the interface will show, not the script behind it.
func parseHunks(t *testing.T, d string) []hunk {
	t.Helper()
	var hunks []hunk
	raw := strings.Split(d, "\n")
	for i := 0; i < len(raw); {
		line := raw[i]
		if line == "" {
			i++
			continue
		}
		m := hunkHeader.FindStringSubmatch(line)
		if m == nil {
			t.Fatalf("line %d is not a hunk header: %q", i+1, line)
		}
		h := hunk{aStart: atoi(t, m[1]), aLen: 1, bStart: atoi(t, m[3]), bLen: 1}
		if m[2] != "" {
			h.aLen = atoi(t, m[2])
		}
		if m[4] != "" {
			h.bLen = atoi(t, m[4])
		}
		i++
		for i < len(raw) && raw[i] != "" && !strings.HasPrefix(raw[i], "@@ ") {
			line := raw[i]
			if line == "" {
				t.Fatalf("empty line in a hunk at %d", i+1)
			}
			if line[0] != ' ' && line[0] != '-' && line[0] != '+' {
				t.Fatalf("line %d has no prefix: %q", i+1, line)
			}
			text := line[1:] + "\n"
			i++
			if i < len(raw) && strings.HasPrefix(raw[i], `\ No newline at end of file`) {
				text = line[1:]
				i++
			}
			h.lines = append(h.lines, hunkLine{kind: line[0], text: text})
		}
		hunks = append(hunks, h)
	}
	return hunks
}

func atoi(t *testing.T, s string) int {
	t.Helper()
	n, err := strconv.Atoi(s)
	if err != nil {
		t.Fatalf("number %q: %v", s, err)
	}
	return n
}

// verifyUnified checks a printed diff against the two texts
// independently of the code that printed it: the ranges add up, every
// line is at the position it names, lines that are not shown are equal in
// both texts, each hunk carries at most n lines of context on either
// side, and changes that are shown in different hunks are more than 2n
// unchanged lines apart.
func verifyUnified(t *testing.T, a, b []byte, n int, d string) {
	t.Helper()
	la, lb := splitLines(a), splitLines(b)
	ai, bi := 0, 0
	firstHunk := true
	prevLastChange := 0
	for _, h := range parseHunks(t, d) {
		startA := h.aStart
		if h.aLen == 0 {
			startA++
		}
		startB := h.bStart
		if h.bLen == 0 {
			startB++
		}
		// The lines between the previous hunk and this one are untouched
		// in both texts.
		for ai < startA-1 {
			if bi >= len(lb) || la[ai] != lb[bi] {
				t.Fatalf("unchanged line between hunks differs: %q and %q", la[ai], lb[bi])
			}
			ai++
			bi++
		}
		if bi != startB-1 {
			t.Fatalf("hunk %d starts at b line %d, walked to %d", h.aStart, startB, bi+1)
		}
		var aLen, bLen int
		leading, trailing := 0, 0
		firstChange, lastChange := 0, 0
		seenChange := false
		for _, l := range h.lines {
			switch l.kind {
			case ' ':
				if ai >= len(la) || bi >= len(lb) || la[ai] != l.text || lb[bi] != l.text {
					t.Fatalf("context %q does not match the texts", l.text)
				}
				ai++
				bi++
				aLen++
				bLen++
				if seenChange {
					trailing++
				} else {
					leading++
				}
			case '-':
				if ai >= len(la) || la[ai] != l.text {
					t.Fatalf("deletion %q does not match the text", l.text)
				}
				if !seenChange {
					seenChange, firstChange = true, ai
				}
				ai++
				aLen++
				lastChange, trailing = ai, 0
			case '+':
				if bi >= len(lb) || lb[bi] != l.text {
					t.Fatalf("addition %q does not match the text", l.text)
				}
				if !seenChange {
					seenChange, firstChange = true, ai
				}
				bi++
				bLen++
				lastChange, trailing = ai, 0
			}
		}
		if aLen != h.aLen || bLen != h.bLen {
			t.Fatalf("hunk @@ -%d,%d +%d,%d @@ holds %d and %d lines", h.aStart, h.aLen, h.bStart, h.bLen, aLen, bLen)
		}
		if !seenChange {
			t.Fatalf("hunk @@ -%d,%d +%d,%d @@ has no change", h.aStart, h.aLen, h.bStart, h.bLen)
		}
		if leading > n || trailing > n {
			t.Fatalf("hunk @@ -%d,%d +%d,%d @@ has %d and %d context lines, want at most %d", h.aStart, h.aLen, h.bStart, h.bLen, leading, trailing, n)
		}
		if !firstHunk && firstChange-prevLastChange <= 2*n {
			t.Fatalf("changes %d and more are only %d lines apart with %d lines of context\na=%q\nb=%q\n%s", prevLastChange, firstChange-prevLastChange, n, a, b, d)
		}
		prevLastChange = lastChange
		firstHunk = false
	}
	for ai < len(la) || bi < len(lb) {
		if ai >= len(la) || bi >= len(lb) || la[ai] != lb[bi] {
			t.Fatalf("the texts still differ after the last hunk")
		}
		ai++
		bi++
	}
}

// TestDiffScript checks the diff of many small texts against the edit
// distance, that the script is valid and that applying it gives the
// second text.
func TestDiffScript(t *testing.T) {
	rng := rand.New(rand.NewSource(11))
	words := []string{"a\n", "b\n", "c\n", "", "d", "e\n\n", "f\n"}
	makeText := func() []byte {
		var buf bytes.Buffer
		for i, count := 0, rng.Intn(24); i < count; i++ {
			buf.WriteString(words[rng.Intn(len(words))])
		}
		return buf.Bytes()
	}
	for iter := 0; iter < 1500; iter++ {
		a, b := makeText(), makeText()
		for _, n := range []int{0, 1, 3} {
			d := Diff(a, b, n)
			if d == "" {
				if !bytes.Equal(a, b) {
					t.Fatalf("iter %d: identical diff for\na=%q\nb=%q", iter, a, b)
				}
				continue
			}
			verifyUnified(t, a, b, n, d)
			if got := applyDiff(t, a, d); !bytes.Equal(got, b) {
				t.Fatalf("iter %d n=%d: applying\na=%q\nb=%q\n%s\ngives %q", iter, n, a, b, d, got)
			}
			changed := 0
			for _, h := range parseHunks(t, d) {
				for _, l := range h.lines {
					if l.kind != ' ' {
						changed++
					}
				}
			}
			if want := editDistance(splitLines(a), splitLines(b)); changed != want {
				t.Fatalf("iter %d: %d changed lines, shortest is %d\na=%q\nb=%q\n%s", iter, changed, want, a, b, d)
			}
		}
	}
}

// editDistance is the number of inserted and deleted lines of the
// shortest script, by the textbook dynamic program.
func editDistance(a, b []string) int {
	prev := make([]int, len(b)+1)
	cur := make([]int, len(b)+1)
	for j := range prev {
		prev[j] = j
	}
	for i := 1; i <= len(a); i++ {
		cur[0] = i
		for j := 1; j <= len(b); j++ {
			if a[i-1] == b[j-1] {
				cur[j] = prev[j-1]
			} else if prev[j] < cur[j-1] {
				cur[j] = prev[j] + 1
			} else {
				cur[j] = cur[j-1] + 1
			}
		}
		prev, cur = cur, prev
	}
	return prev[len(b)]
}

func TestDiffFiles(t *testing.T) {
	dir := t.TempDir()
	a := filepath.Join(dir, "a.scm")
	b := filepath.Join(dir, "b.scm")
	if err := os.WriteFile(a, []byte("(define %system 1)\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(b, []byte("(define %system 2)\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	got, err := DiffFiles(a, b, 3)
	if err != nil {
		t.Fatal(err)
	}
	want := "@@ -1 +1 @@\n-(define %system 1)\n+(define %system 2)\n"
	if got != want {
		t.Fatalf("diff = %q, want %q", got, want)
	}
	if _, err := DiffFiles(a, filepath.Join(dir, "missing"), 3); err == nil {
		t.Fatal("missing file: want an error")
	}
}

func TestPendingOf(t *testing.T) {
	dir := t.TempDir()
	write := func(name, text string) string {
		path := filepath.Join(dir, name)
		if err := os.WriteFile(path, []byte(text), 0o644); err != nil {
			t.Fatal(err)
		}
		return path
	}
	bundle := write("bundle.scm", "(define %system 2)\n")
	current := write("current.scm", "(define %system 1)\n")
	same := write("same.scm", "(define %system 2)\n")
	empty := write("empty.scm", "")

	t.Run("nothing to compare", func(t *testing.T) {
		p, err := PendingOf("", "", "", "")
		if err != nil {
			t.Fatal(err)
		}
		if p.System.Changed() || p.Home.Changed() || p.System.Unified(3) != "" || p.Home.Unified(3) != "" {
			t.Fatalf("pending = %+v, want two empty same layers", p)
		}
	})
	t.Run("same content", func(t *testing.T) {
		p, err := PendingOf(same, bundle, "", "")
		if err != nil {
			t.Fatal(err)
		}
		if p.System.Changed() || p.System.Unified(3) != "" {
			t.Fatalf("pending = %+v, want the system layer same", p)
		}
		if p.Home.Changed() {
			t.Fatalf("pending = %+v, want the home layer same", p)
		}
	})
	t.Run("changed system layer", func(t *testing.T) {
		p, err := PendingOf(bundle, current, "", "")
		if err != nil {
			t.Fatal(err)
		}
		if !p.System.Changed() || p.Home.Changed() {
			t.Fatalf("pending = %+v, want the system layer changed and no home layer", p)
		}
		want := "@@ -1 +1 @@\n-(define %system 1)\n+(define %system 2)\n"
		if p.System.Unified(3) != want {
			t.Fatalf("system diff = %q, want %q", p.System.Unified(3), want)
		}
	})
	t.Run("no generation yet", func(t *testing.T) {
		p, err := PendingOf(bundle, "", "", "")
		if err != nil {
			t.Fatal(err)
		}
		if !p.System.Changed() {
			t.Fatal("system layer reported same without a current generation")
		}
		want := "@@ -0,0 +1 @@\n+(define %system 2)\n"
		if p.System.Unified(3) != want {
			t.Fatalf("system diff = %q, want %q", p.System.Unified(3), want)
		}
	})
	t.Run("empty bundle", func(t *testing.T) {
		p, err := PendingOf(empty, "", "", "")
		if err != nil {
			t.Fatal(err)
		}
		if p.System.Changed() || p.System.Unified(3) != "" {
			t.Fatalf("pending = %+v, want an empty bundle to be nothing pending", p)
		}
	})
	t.Run("layer without a bundle", func(t *testing.T) {
		// A repository without a home entry does not manage the machine's
		// home generation; that is nothing pending, not a deletion.
		p, err := PendingOf(current, current, "", same)
		if err != nil {
			t.Fatal(err)
		}
		if p.Home.Changed() || p.Home.Unified(3) != "" {
			t.Fatalf("pending = %+v, want the home layer left alone", p)
		}
	})
	t.Run("missing bundle", func(t *testing.T) {
		if _, err := PendingOf(filepath.Join(dir, "missing"), current, "", ""); err == nil {
			t.Fatal("missing bundle: want an error")
		}
	})
	t.Run("missing current", func(t *testing.T) {
		if _, err := PendingOf(bundle, filepath.Join(dir, "missing"), "", ""); err == nil {
			t.Fatal("missing current generation: want an error")
		}
	})
}

func TestSummary(t *testing.T) {
	for _, tc := range []struct{ line, want string }{
		{"feat: 添加包", "feat: 添加包"},
		{"  fix: 修剪世代  ", "fix: 修剪世代"},
		{"", ""},
	} {
		if got := Summary(tc.line); got != tc.want {
			t.Errorf("Summary(%q) = %q, want %q", tc.line, got, tc.want)
		}
	}
}

func ExampleDiff() {
	fmt.Print(Diff([]byte("a\n"), []byte("b\n"), 0))
	// Output:
	// @@ -1 +1 @@
	// -a
	// +b
}
