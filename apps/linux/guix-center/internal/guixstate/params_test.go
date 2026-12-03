package guixstate

import (
	"os"
	"path/filepath"
	"reflect"
	"testing"
)

func TestParseParams(t *testing.T) {
	params, err := parseParams(readTestdata(t, "parameters.txt"))
	if err != nil {
		t.Fatal(err)
	}
	if params.Label != "GNU with Linux-Cachyos 7.3.5-2" {
		t.Errorf("label = %q", params.Label)
	}
	if params.RootDevice != "tmpfs" {
		t.Errorf("root = %q", params.RootDevice)
	}
	if params.Kernel != "/gnu/store/6xsp6fzmy8cji2f03h8j5alhvm16zwn9-linux-cachyos-7.3.5-2/bzImage" {
		t.Errorf("kernel = %q", params.Kernel)
	}
	if params.Initrd != "/gnu/store/k447iji89c7v3y5ll5hd9xfxj7pqk56w-combined-initrd/initrd.img" {
		t.Errorf("initrd = %q", params.Initrd)
	}
	if params.Bootloader != "grub-efi-removable-bootloader" {
		t.Errorf("bootloader = %q", params.Bootloader)
	}
	if params.Locale != "zh_CN.utf8" {
		t.Errorf("locale = %q", params.Locale)
	}
	if len(params.KernelArguments) < 15 {
		t.Fatalf("kernel arguments = %v", params.KernelArguments)
	}
	if params.KernelArguments[0] != "resume=169557cc-00a4-448c-9bb6-7bd80fc2b023" {
		t.Errorf("first argument = %q", params.KernelArguments[0])
	}
	want := map[string]bool{
		"quiet":               false,
		"zswap.enabled=1":     false,
		"module_blacklist=xe": false,
	}
	for _, argument := range params.KernelArguments {
		if _, ok := want[argument]; ok {
			want[argument] = true
		}
	}
	for argument, found := range want {
		if !found {
			t.Errorf("missing kernel argument %q", argument)
		}
	}
}

func TestReadParamsFrom(t *testing.T) {
	dir := t.TempDir()
	params := filepath.Join(dir, "parameters")
	hostname := filepath.Join(dir, "hostname")
	timezone := filepath.Join(dir, "timezone")
	config := filepath.Join(dir, "config.scm")
	write := func(path, content string) {
		t.Helper()
		if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write(params, `(boot-parameters (version 1) (label "L") (kernel-arguments ("a" "b")))`)
	write(hostname, "host\n")
	write(timezone, "Asia/Shanghai\n")
	write(config, `(operating-system (timezone "Europe/Berlin"))`)
	got := readParamsFrom(params, hostname, timezone, config)
	if got.Label != "L" || got.HostName != "host" || got.Timezone != "Asia/Shanghai" {
		t.Errorf("params = %+v", got)
	}
	if len(got.KernelArguments) != 2 {
		t.Errorf("arguments = %v", got.KernelArguments)
	}

	write(timezone, "\n")
	got = readParamsFrom(params, hostname, timezone, config)
	if got.Timezone != "Europe/Berlin" {
		t.Errorf("timezone fallback = %q", got.Timezone)
	}
}

func TestParseParamsEmpty(t *testing.T) {
	params, err := parseParams(nil)
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(params, Params{}) {
		t.Errorf("params = %+v", params)
	}
}
