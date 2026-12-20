// SPDX-License-Identifier: LicenseRef-MITNC-1.0
// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>

package testenv

import (
	"os/exec"
	"strings"
	"testing"
)

// 假机器自身的固化测试：伪造程序的行为是全部端到端测试的地基，
// 地基漂移时失败先落在这里而不是散落在各条命令的断言里。

func TestFakeGuixAnswersAndLogs(t *testing.T) {
	e := New(t)
	out, err := exec.Command("guix", "system", "list-generations").CombinedOutput()
	if err != nil {
		t.Fatalf("list-generations: %v\n%s", err, out)
	}
	if !strings.Contains(string(out), "Generation 1") {
		t.Errorf("default generation missing: %s", out)
	}
	if !e.Ran("guix system list-generations") {
		t.Errorf("invocation not logged:\n%s", e.Log())
	}
}

func TestFakeGuixTimeMachineUnwrap(t *testing.T) {
	e := New(t)
	_, err := exec.Command("guix", "time-machine", "-C", "/tmp/lock", "--", "system", "reconfigure", "/tmp/x.scm").CombinedOutput()
	if err != nil {
		t.Fatalf("reconfigure: %v", err)
	}
	if !e.Ran("time-machine") {
		t.Errorf("wrapping should stay visible in the log:\n%s", e.Log())
	}
}

func TestFakeGuixFailInjection(t *testing.T) {
	e := New(t)
	e.Fail("pull")
	out, err := exec.Command("guix", "pull", "--channels=/tmp/x").CombinedOutput()
	if err == nil {
		t.Fatalf("injected failure did not fail: %s", out)
	}
	e.Unfail("pull")
	if _, err := exec.Command("guix", "pull").CombinedOutput(); err != nil {
		t.Fatalf("unfail did not lift the failure: %v", err)
	}
}

func TestFakeGuixDescribeSteering(t *testing.T) {
	e := New(t)
	out, _ := exec.Command("guix", "describe", "-f", "channels").CombinedOutput()
	if !strings.Contains(string(out), "aaaaaaaa") {
		t.Fatalf("describe should answer the lock by default: %s", out)
	}
	e.SteerDescribe("(list)")
	out, _ = exec.Command("guix", "describe", "-f", "channels").CombinedOutput()
	if strings.TrimSpace(string(out)) != "(list)" {
		t.Errorf("steered answer missing: %q", out)
	}
}

func TestFakeElevationChain(t *testing.T) {
	e := New(t)
	// sudo -v 验票通过，sudo -- helper run file 执行请求里的 argv。
	out, err := exec.Command(e.Sudo, "-v").CombinedOutput()
	if err != nil {
		t.Fatalf("sudo -v: %v\n%s", err, out)
	}
	if e.Ran("pkexec") && !strings.Contains(e.Log(), "no authentication agent") {
		t.Errorf("nothing should reach pkexec yet")
	}
}

func TestHelperServeProtocol(t *testing.T) {
	e := New(t)
	input := `{"argv":["` + e.Store + `/guix","system","list-generations"],"dir":"/tmp","env":[]}
{"quit":true}
`
	cmd := exec.Command(e.Helper, "serve")
	cmd.Stdin = strings.NewReader(input)
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("serve: %v\n%s", err, out)
	}
	if !strings.Contains(string(out), `"out":"Generation 1`) || !strings.Contains(string(out), `"exit":0`) {
		t.Errorf("frames malformed: %s", out)
	}
}
