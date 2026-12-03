package guixstate

import (
	"context"
	"errors"
	"testing"
	"time"
)

func fakeSources() sources {
	return sources{
		generations: func(_ context.Context, layer Layer) ([]Generation, error) {
			if layer == System {
				return []Generation{{Layer: System, Number: 2, Current: true}}, nil
			}
			return []Generation{{Layer: Home, Number: 3, Current: true}}, nil
		},
		channels: func(context.Context) ([]ChannelCommit, error) {
			return []ChannelCommit{{Name: "guix", Commit: "abc"}}, nil
		},
		installed: func(_ context.Context, profile string) ([]InstalledPackage, error) {
			if profile == "/p2" {
				return nil, errors.New("profile is broken")
			}
			return []InstalledPackage{{Name: "ripgrep", Profile: profile}}, nil
		},
		freeSpace: func() (uint64, error) {
			return 123456, nil
		},
		params: func() Params {
			return Params{HostName: "host", Timezone: "Asia/Shanghai"}
		},
		userServices: func(context.Context) ([]Service, error) {
			return []Service{{Name: "dbus", Status: "started"}}, nil
		},
		systemServices: func(context.Context, Runner) ([]Service, error) {
			return []Service{{Name: "root", Status: "started"}}, nil
		},
		powerProfile: func(context.Context) (string, error) {
			return "balanced", nil
		},
	}
}

func TestCollectPartialFailure(t *testing.T) {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	snapshot := collectWith(ctx, Options{
		Profiles:       []string{"/p1", "/p2"},
		Timeout:        time.Second,
		SystemServices: true,
	}, fakeSources(), &fakeRunner{out: readTestdata(t, "herd.txt")})

	if len(snapshot.System) != 1 || snapshot.System[0].Number != 2 {
		t.Errorf("system = %+v", snapshot.System)
	}
	if len(snapshot.Home) != 1 || snapshot.Home[0].Number != 3 {
		t.Errorf("home = %+v", snapshot.Home)
	}
	if len(snapshot.Channels) != 1 || snapshot.Channels[0].Name != "guix" {
		t.Errorf("channels = %+v", snapshot.Channels)
	}
	if len(snapshot.Installed["/p1"]) != 1 {
		t.Errorf("installed p1 = %+v", snapshot.Installed["/p1"])
	}
	if _, ok := snapshot.Installed["/p2"]; ok {
		t.Error("failed profile is in Installed")
	}
	if snapshot.Errors["installed:/p2"] == nil {
		t.Errorf("errors = %v", snapshot.Errors)
	}
	if snapshot.FreeBytes != 123456 || snapshot.Params.HostName != "host" {
		t.Errorf("free/params = %d %+v", snapshot.FreeBytes, snapshot.Params)
	}
	if snapshot.PowerProfile != "balanced" {
		t.Errorf("power = %q", snapshot.PowerProfile)
	}
	if len(snapshot.Services) != 2 {
		t.Errorf("services = %+v", snapshot.Services)
	}
	if len(snapshot.Errors) != 1 {
		t.Errorf("errors = %v", snapshot.Errors)
	}
	if len(snapshot.Profiles) != 2 || snapshot.Profiles[0] != "/p1" {
		t.Errorf("profiles = %v", snapshot.Profiles)
	}
}

func TestCollectSourceTimeout(t *testing.T) {
	src := fakeSources()
	src.generations = func(ctx context.Context, layer Layer) ([]Generation, error) {
		if layer == System {
			<-ctx.Done()
			return nil, ctx.Err()
		}
		return []Generation{{Layer: Home, Number: 3}}, nil
	}
	start := time.Now()
	snapshot := collectWith(context.Background(), Options{
		Profiles: []string{"/p1"},
		Timeout:  20 * time.Millisecond,
	}, src, nil)
	if elapsed := time.Since(start); elapsed > time.Second {
		t.Fatalf("collection took %v", elapsed)
	}
	if !errors.Is(snapshot.Errors["system-generations"], context.DeadlineExceeded) {
		t.Errorf("errors = %v", snapshot.Errors)
	}
	if len(snapshot.Home) != 1 {
		t.Errorf("home = %+v", snapshot.Home)
	}
	if len(snapshot.Channels) != 1 {
		t.Errorf("channels = %+v", snapshot.Channels)
	}
}

func TestNormalizeProfiles(t *testing.T) {
	profiles := normalizeProfiles([]string{" /a ", "/a", "", "/b"})
	if len(profiles) != 2 || profiles[0] != "/a" || profiles[1] != "/b" {
		t.Errorf("profiles = %v", profiles)
	}
}
