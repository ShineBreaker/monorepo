package deploy

import (
	"bytes"
	"fmt"
	"testing"
)

func stressCheck(t *testing.T, name string, a, b []byte, n int) {
	t.Helper()
	d := Diff(a, b, n)
	verifyUnified(t, a, b, n, d)
	if got := applyDiff(t, a, d); !bytes.Equal(got, b) {
		t.Fatalf("%s: applying the diff does not give b", name)
	}
}

// TestDiffLargeInputs runs the diff over the shapes that stress an LCS
// implementation: a long common text with one change, a shifted
// alternation, a very repetitive text, and two texts with nothing in
// common.
func TestDiffLargeInputs(t *testing.T) {
	var bigA, bigB bytes.Buffer
	for i := 0; i < 20000; i++ {
		fmt.Fprintf(&bigA, "line %d\n", i)
		fmt.Fprintf(&bigB, "line %d\n", i)
	}
	same := bigA.Bytes()
	cases := []struct {
		name string
		a, b []byte
		n    int
	}{
		{"identical", same, same, 3},
		{"one change", same, bytes.Replace(same, []byte("line 10000\n"), []byte("changed\n"), 1), 3},
		{"deletion", same, append(append([]byte(nil), same[:100]...), same[101:]...), 3},
	}
	var altA, altB bytes.Buffer
	for i := 0; i < 2000; i++ {
		fmt.Fprintf(&altA, "%d\n", i%2)
		fmt.Fprintf(&altB, "%d\n", (i+1)%2)
	}
	cases = append(cases,
		struct {
			name string
			a, b []byte
			n    int
		}{"shifted alternation", altA.Bytes(), altB.Bytes(), 1})
	repeated := bytes.Repeat([]byte("x\n"), 5000)
	cases = append(cases,
		struct {
			name string
			a, b []byte
			n    int
		}{"repetitive", repeated, append(append([]byte(nil), repeated[:2]...), repeated[3:]...), 3})
	var push, pull []byte
	for i := 0; i < 3000; i++ {
		push = append(push, fmt.Sprintf("a%d\n", i)...)
		pull = append(pull, fmt.Sprintf("b%d\n", i)...)
	}
	cases = append(cases,
		struct {
			name string
			a, b []byte
			n    int
		}{"nothing in common", push, pull, 0},
		struct {
			name string
			a, b []byte
			n    int
		}{"nothing in common with context", push, pull, 3})
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			stressCheck(t, tc.name, tc.a, tc.b, tc.n)
			// And in the other direction: the diff must not depend on
			// which text comes first.
			stressCheck(t, tc.name+" reversed", tc.b, tc.a, tc.n)
		})
	}
}
