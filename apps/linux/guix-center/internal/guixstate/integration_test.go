//go:build integration

package guixstate

import (
	"context"
	"testing"
	"time"
)

func TestIntegrationSources(t *testing.T) {
	ctx, cancel := context.WithTimeout(context.Background(), 90*time.Second)
	defer cancel()

	system, err := Generations(ctx, System)
	if err != nil {
		t.Fatalf("system generations: %v", err)
	}
	home, err := Generations(ctx, Home)
	if err != nil {
		t.Fatalf("home generations: %v", err)
	}
	channels, err := Channels(ctx)
	if err != nil {
		t.Fatalf("channels: %v", err)
	}
	installed, err := Installed(ctx, defaultProfiles()[0])
	if err != nil {
		t.Fatalf("installed: %v", err)
	}
	free, err := FreeSpace()
	if err != nil {
		t.Fatalf("free space: %v", err)
	}
	params := ReadParams()
	services, err := UserServices(ctx)
	if err != nil {
		t.Fatalf("user services: %v", err)
	}
	power, err := PowerProfile(ctx)
	if err != nil {
		t.Fatalf("power profile: %v", err)
	}
	t.Logf("guix=%q system generations=%d home generations=%d channels=%d installed=%d free=%d hostname=%q timezone=%q services=%d power=%q",
		GuixPath(), len(system), len(home), len(channels), len(installed), free, params.HostName, params.Timezone, len(services), power)
	if len(system) == 0 || len(channels) == 0 {
		t.Error("empty system generations or channels")
	}
}

func TestIntegrationCollect(t *testing.T) {
	ctx, cancel := context.WithTimeout(context.Background(), 90*time.Second)
	defer cancel()
	snapshot := Collect(ctx, Options{Timeout: 30 * time.Second})
	t.Logf("collected at %s: system=%d home=%d channels=%d profiles=%d installed=%d free=%d power=%q services=%d errors=%v",
		snapshot.CollectedAt.Format(time.RFC3339), len(snapshot.System), len(snapshot.Home), len(snapshot.Channels),
		len(snapshot.Profiles), len(snapshot.Installed), snapshot.FreeBytes, snapshot.PowerProfile, len(snapshot.Services), snapshot.Errors)
	for _, name := range []string{"system-generations", "home-generations", "channels", "free-space", "user-services"} {
		if err := snapshot.Errors[name]; err != nil {
			t.Errorf("%s: %v", name, err)
		}
	}
}
