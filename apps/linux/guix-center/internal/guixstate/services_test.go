package guixstate

import (
	"context"
	"errors"
	"strings"
	"testing"
)

type fakeRunner struct {
	argv []string
	out  []byte
	err  error
}

func (r *fakeRunner) Run(_ context.Context, argv []string) ([]byte, error) {
	r.argv = append([]string(nil), argv...)
	return r.out, r.err
}

func TestParseServices(t *testing.T) {
	services := parseServices(readTestdata(t, "herd.txt"), Home, false)
	if len(services) != 32 {
		t.Fatalf("services = %d, want 32", len(services))
	}
	byName := make(map[string]Service)
	for _, service := range services {
		byName[service.Name] = service
	}
	cases := map[string]string{
		"ac-cpu-dma-policy":   "started",
		"kdeconnect":          "stopped",
		"flatpak-user-update": "started",
		"adhoc-services":      "one-shot",
	}
	for name, want := range cases {
		service, ok := byName[name]
		if !ok {
			t.Errorf("missing service %q", name)
			continue
		}
		if service.Status != want {
			t.Errorf("%s status = %q, want %q", name, service.Status, want)
		}
		if service.Layer != Home || service.Privileged {
			t.Errorf("%s = %+v", name, service)
		}
	}
}

func TestSystemServicesOf(t *testing.T) {
	runner := &fakeRunner{out: readTestdata(t, "herd.txt")}
	services, err := SystemServicesOf(context.Background(), runner)
	if err != nil {
		t.Fatal(err)
	}
	if len(services) != 32 {
		t.Fatalf("services = %d", len(services))
	}
	if services[0].Layer != System || !services[0].Privileged {
		t.Errorf("first = %+v", services[0])
	}
	want := []string{"herd", "-s", "/var/run/shepherd/socket", "status"}
	if strings.Join(runner.argv, " ") != strings.Join(want, " ") {
		t.Errorf("argv = %v", runner.argv)
	}
}

func TestSystemServicesOfError(t *testing.T) {
	want := errors.New("denied")
	_, err := SystemServicesOf(context.Background(), &fakeRunner{err: want})
	if !errors.Is(err, want) {
		t.Fatalf("err = %v", err)
	}
	if _, err := SystemServicesOf(context.Background(), nil); err == nil {
		t.Fatal("nil runner did not fail")
	}
}
