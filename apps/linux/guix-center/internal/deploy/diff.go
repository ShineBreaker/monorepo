// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package deploy

import (
	"bytes"
	"fmt"
	"os"
	"strconv"
	"strings"
)

func diff(a, b []byte, n int) string {
	if bytes.Equal(a, b) {
		return ""
	}
	if n < 0 {
		n = 0
	}
	la, lb := splitLines(a), splitLines(b)
	ids := make(map[string]int, len(la)+len(lb))
	script := editScript(numberLines(la, ids), numberLines(lb, ids))
	return formatHunks(script, la, lb, n)
}

func diffFiles(a, b string, n int) (string, error) {
	pair, err := ReadComparison(a, b)
	if err != nil {
		return "", err
	}
	return diff([]byte(pair.Old.Text), []byte(pair.New.Text), n), nil
}

func readFileText(path string) (FileText, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return FileText{}, fmt.Errorf("读取 %s: %w", path, err)
	}
	return FileText{Path: path, Text: string(data)}, nil
}

// diffContext is the context of the pending diffs.
const diffContext = 3

func pendingOf(bundle, current, homeBundle, homeCurrent string) (Pending, error) {
	var p Pending
	var err error
	if p.SystemDiff, p.SystemSame, err = pairDiff(bundle, current); err != nil {
		return Pending{}, err
	}
	if p.HomeDiff, p.HomeSame, err = pairDiff(homeBundle, homeCurrent); err != nil {
		return Pending{}, err
	}
	return p, nil
}

// pairDiff is one layer of pendingOf. A layer without a bundle has
// nothing to apply, whatever the machine holds; a bundle without a
// current generation is pending in full, shown as added lines.
func pairDiff(bundle, current string) (text string, same bool, err error) {
	switch {
	case bundle == "":
		return "", true, nil
	case current == "":
		data, err := os.ReadFile(bundle)
		if err != nil {
			return "", false, fmt.Errorf("读取 %s: %w", bundle, err)
		}
		if len(data) == 0 {
			return "", true, nil
		}
		return diff(nil, data, diffContext), false, nil
	default:
		// The diff reads from the deployed generation to the bundle, so
		// that "-" is what leaves and "+" is what applying adds.
		d, err := diffFiles(current, bundle, diffContext)
		if err != nil {
			return "", false, err
		}
		return d, d == "", nil
	}
}

// splitLines keeps the newline on every line but a last one without it;
// an empty text has no lines.
func splitLines(b []byte) []string {
	if len(b) == 0 {
		return nil
	}
	lines := make([]string, 0, bytes.Count(b, []byte{'\n'})+1)
	for len(b) > 0 {
		i := bytes.IndexByte(b, '\n')
		if i < 0 {
			lines = append(lines, string(b))
			break
		}
		lines = append(lines, string(b[:i+1]))
		b = b[i+1:]
	}
	return lines
}

// numberLines maps every distinct line to a number, so that the
// comparison works on ints. Both texts share ids, so that a line of one
// is only ever equal to the same line of the other.
func numberLines(lines []string, ids map[string]int) []int {
	numbers := make([]int, len(lines))
	for i, l := range lines {
		id, ok := ids[l]
		if !ok {
			id = len(ids)
			ids[l] = id
		}
		numbers[i] = id
	}
	return numbers
}

// op is one line of the script: a line of a deleted with "-", a line of
// b added with "+", or a line common to both with " ". a and b are the
// line's indexes, -1 when it has none.
type op struct {
	kind byte
	a, b int
}

// editScript is the shortest script that turns a into b, in order.
func editScript(a, b []int) []op {
	pairs := lcs(a, b)
	script := make([]op, 0, len(a)+len(b))
	pa, pb := -1, -1
	emit := func(a2, b2 int) {
		for i := pa + 1; i < a2; i++ {
			script = append(script, op{'-', i, -1})
		}
		for j := pb + 1; j < b2; j++ {
			script = append(script, op{'+', -1, j})
		}
	}
	for _, m := range pairs {
		emit(m[0], m[1])
		script = append(script, op{' ', m[0], m[1]})
		pa, pb = m[0], m[1]
	}
	emit(len(a), len(b))
	return script
}

// lcs returns the matched index pairs of the longest common subsequence
// of a and b, in order.
func lcs(a, b []int) [][2]int {
	var pairs [][2]int
	var rec func(a, b []int, offa, offb int)
	rec = func(a, b []int, offa, offb int) {
		// The common prefix is matched outright.
		i := 0
		for i < len(a) && i < len(b) && a[i] == b[i] {
			pairs = append(pairs, [2]int{offa + i, offb + i})
			i++
		}
		a, b, offa, offb = a[i:], b[i:], offa+i, offb+i
		// The common suffix is matched after the middle, so the order holds.
		s := 0
		for s < len(a) && s < len(b) && a[len(a)-1-s] == b[len(b)-1-s] {
			s++
		}
		a, b = a[:len(a)-s], b[:len(b)-s]
		switch {
		case len(a) == 0 && len(b) == 0:
		case len(a) == 0 || len(b) == 0:
			// Nothing but insertions or deletions: no pairs to add.
		default:
			_, x, y, u, v := middleSnake(a, b)
			rec(a[:x], b[:y], offa, offb)
			for k := 0; k < u-x; k++ {
				pairs = append(pairs, [2]int{offa + x + k, offb + y + k})
			}
			rec(a[u:], b[v:], offa+u, offb+v)
		}
		for k := 0; k < s; k++ {
			pairs = append(pairs, [2]int{offa + len(a) + k, offb + len(b) + k})
		}
	}
	rec(a, b, 0, 0)
	return pairs
}

// middleSnake finds the middle snake of the shortest edit path from a
// to b, as Myers' linear-space refinement does: the index pair where the
// snake starts and where it ends, with b's index counted from 0. Both
// must be non-empty and differ in their first element, as the caller
// has trimmed the common prefix and suffix.
func middleSnake(a, b []int) (d, x0, y0, x1, y1 int) {
	n, m := len(a), len(b)
	delta := n - m
	odd := delta%2 != 0
	max := (n + m + 1) / 2
	// vf and vb hold the furthest x reached on each diagonal, forward
	// from the start and backward from the end, indexed by k+max.
	vf := make([]int, 2*max+2)
	vb := make([]int, 2*max+2)
	vf[max+1], vb[max+1] = 0, 0
	for d := 0; d <= max; d++ {
		for k := -d; k <= d; k += 2 {
			var x int
			if k == -d || (k != d && vf[max+k-1] < vf[max+k+1]) {
				x = vf[max+k+1]
			} else {
				x = vf[max+k-1] + 1
			}
			y := x - k
			sx, sy := x, y
			for x < n && y < m && a[x] == b[y] {
				x, y = x+1, y+1
			}
			vf[max+k] = x
			if odd && delta-(d-1) <= k && k <= delta+(d-1) && vf[max+k]+vb[max+delta-k] >= n {
				return 2*d - 1, sx, sy, x, y
			}
		}
		for k := -d; k <= d; k += 2 {
			var x int
			if k == -d || (k != d && vb[max+k-1] < vb[max+k+1]) {
				x = vb[max+k+1]
			} else {
				x = vb[max+k-1] + 1
			}
			y := x - k
			sx, sy := x, y
			for x < n && y < m && a[n-1-x] == b[m-1-y] {
				x, y = x+1, y+1
			}
			vb[max+k] = x
			// The reverse diagonal k meets the forward diagonal delta-k,
			// which the forward pass of this same d has just covered.
			if !odd && delta-d <= k && k <= delta+d && vf[max+delta-k]+vb[max+k] >= n {
				// Counted from the end: the snake runs from (n-x, m-y)
				// back to (n-sx, m-sy) in forward coordinates.
				return 2 * d, n - x, m - y, n - sx, m - sy
			}
		}
	}
	panic("middle snake not found")
}

// formatHunks groups the script's changed lines into hunks separated by
// more than 2n unchanged lines and prints each with up to n lines of
// context on both sides.
func formatHunks(script []op, la, lb []string, n int) string {
	var changes []int
	for i, o := range script {
		if o.kind != ' ' {
			changes = append(changes, i)
		}
	}
	var sb strings.Builder
	for i := 0; i < len(changes); {
		first := changes[i]
		last := first
		j := i + 1
		for j < len(changes) && changes[j]-last-1 <= 2*n {
			last = changes[j]
			j++
		}
		i = j
		lo, hi := first-n, last+n
		if lo < 0 {
			lo = 0
		}
		if hi > len(script)-1 {
			hi = len(script) - 1
		}
		aStart, aLen, bStart, bLen := 1, 0, 1, 0
		for _, o := range script[:lo] {
			if o.kind != '+' {
				aStart++
			}
			if o.kind != '-' {
				bStart++
			}
		}
		for _, o := range script[lo : hi+1] {
			if o.kind != '+' {
				aLen++
			}
			if o.kind != '-' {
				bLen++
			}
		}
		fmt.Fprintf(&sb, "@@ -%s +%s @@\n", hunkRange(aStart, aLen), hunkRange(bStart, bLen))
		for _, o := range script[lo : hi+1] {
			var line string
			if o.kind == '+' {
				line = lb[o.b]
			} else {
				line = la[o.a]
			}
			sb.WriteByte(o.kind)
			sb.WriteString(line)
			if !strings.HasSuffix(line, "\n") {
				sb.WriteString("\n\\ No newline at end of file\n")
			}
		}
	}
	return sb.String()
}

// hunkRange is the "start,length" of a hunk header, with the length
// left out when it is 1 and the start moved to the line before when it
// is 0, as diff prints them.
func hunkRange(start, length int) string {
	switch length {
	case 1:
		return strconv.Itoa(start)
	case 0:
		return strconv.Itoa(start-1) + ",0"
	}
	return strconv.Itoa(start) + "," + strconv.Itoa(length)
}
