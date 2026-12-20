// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package config

import (
	"testing"
)

const machineCompositeRepo = "testdata/machine-composite"

// TestCompositeMachineRefs scans machine calls nested inside a field value:
// the key list is read-only metadata, the field itself stays a computed
// value, and a whole-value reference keeps using Field.Machine instead.
func TestCompositeMachineRefs(t *testing.T) {
	m := mustLoad(t, machineCompositeRepo)

	tests := []struct {
		field string
		keys  []string
	}{
		// (string-append "Etc/" (machine-required 'tz)): a computed string
		// that reads one archive key.
		{field: "timezone", keys: []string{"tz"}},
		// The kernel arguments append reads two keys at different depths:
		// the string-append element and the direct machine slice.
		{field: "kernel-arguments", keys: []string{"swap-uuid", "kernel-hardware-arguments"}},
	}
	for _, test := range tests {
		t.Run(test.field, func(t *testing.T) {
			f := machineRefField(t, m, test.field)
			if f.Machine != nil {
				t.Fatalf("%s 整体不是 machine-ref，却被标成 Machine", test.field)
			}
			if got := f.MachineRefsInComposite; !equalStrings(got, test.keys) {
				t.Errorf("MachineRefsInComposite = %v, want %v", got, test.keys)
			}
		})
	}

	// The same machine list appears as an append anchor on the field: the
	// anchor is read-only and carries the archive size.
	args := machineRefField(t, m, "kernel-arguments")
	var slice *MachineSlice
	sliceIndex := -1
	for i := range args.Anchors {
		if args.Anchors[i].Machine != nil {
			slice = args.Anchors[i].Machine
			sliceIndex = i
		}
	}
	if slice == nil {
		t.Fatalf("kernel-arguments 的机器切片 anchor 丢失: %+v", args.Anchors)
	}
	if slice.Key != "kernel-hardware-arguments" || !slice.Found || slice.Count != 2 {
		t.Errorf("anchor slice = %+v, want 2 items", slice)
	}
	if sliceIndex < 0 || args.Anchors[sliceIndex].Editable {
		t.Errorf("机器切片 anchor 应为只读: %+v", args.Anchors)
	}

	// A whole-value reference stays on Machine; the composite list is empty
	// so the interface labels it once, not twice.
	host := machineRefField(t, m, "host-name")
	if host.Machine == nil || host.Machine.Key != "host-name" {
		t.Fatalf("host-name Machine = %+v", host.Machine)
	}
	if len(host.MachineRefsInComposite) != 0 {
		t.Errorf("整体机器引用的复合键列表 = %v, want empty", host.MachineRefsInComposite)
	}
}

// TestKernelArgumentsMachineSlice reads an append argument that the machine
// archive supplies as a list: the collection keeps its literal items and
// exposes the slice with the archive's item count, read-only.
func TestKernelArgumentsMachineSlice(t *testing.T) {
	m := mustLoad(t, machineCompositeRepo)
	c, err := m.Collection("lib/kernel.scm#%system-kernel-arguments")
	if err != nil {
		t.Fatal(err)
	}
	if c.Kind != Strings {
		t.Fatalf("kind = %s, want strings", c.Kind)
	}
	if got := packageValues(c); !equalStrings(got, []string{"quiet", "loglevel=0"}) {
		t.Errorf("items = %v", got)
	}
	if len(c.MachineSlices) != 1 {
		t.Fatalf("MachineSlices = %+v, want one", c.MachineSlices)
	}
	slice := c.MachineSlices[0]
	if slice.Key != "kernel-hardware-arguments" || !slice.Required {
		t.Errorf("slice = %+v", slice)
	}
	if slice.File != "machines/redmi.scm" || !slice.Found || slice.Count != 2 {
		t.Errorf("slice resolution = %+v, want file redmi.scm found with 2 items", slice)
	}

	// Without a machine archive the slice is still shown, as missing.
	m = mustLoad(t, "testdata/kind-inference")
	c, err = m.Collection("lib/kernel.scm#%system-kernel-arguments")
	if err != nil {
		t.Fatal(err)
	}
	if len(c.MachineSlices) != 1 {
		t.Fatalf("无档案时 MachineSlices = %+v", c.MachineSlices)
	}
	if c.MachineSlices[0].Found || c.MachineSlices[0].Count != 0 {
		t.Errorf("无档案时 slice = %+v", c.MachineSlices[0])
	}
}
