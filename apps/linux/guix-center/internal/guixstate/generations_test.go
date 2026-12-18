package guixstate

import (
	"os"
	"path/filepath"
	"testing"
	"time"
)

func readTestdata(t *testing.T, name string) []byte {
	t.Helper()
	data, err := os.ReadFile(filepath.Join("testdata", name))
	if err != nil {
		t.Fatal(err)
	}
	return data
}

func TestParseSystemGenerations(t *testing.T) {
	generations, err := parseGenerations(System, readTestdata(t, "system-generations.txt"))
	if err != nil {
		t.Fatal(err)
	}
	if len(generations) != 3 {
		t.Fatalf("generations = %d, want 3", len(generations))
	}
	if got := []int{generations[0].Number, generations[1].Number, generations[2].Number}; got[0] != 831 || got[1] != 830 || got[2] != 829 {
		t.Fatalf("numbers = %v, want newest first", got)
	}
	current := generations[0]
	if !current.Current {
		t.Error("newest generation is not marked current")
	}
	if current.Layer != System {
		t.Errorf("layer = %q", current.Layer)
	}
	wantTime := time.Date(2026, time.December, 2, 20, 30, 8, 0, time.Local)
	if !current.Time.Equal(wantTime) {
		t.Errorf("time = %v, want %v", current.Time, wantTime)
	}
	if current.Label != "GNU with Linux-Cachyos 7.3.5-2" {
		t.Errorf("label = %q", current.Label)
	}
	if current.Kernel != "/gnu/store/6xsp6fzmy8cji2f03h8j5alhvm16zwn9-linux-cachyos-7.3.5-2/bzImage" {
		t.Errorf("kernel = %q", current.Kernel)
	}
	if current.ConfigFile != "/gnu/store/6yw5pnkm4pq4xz3ir7y7mlbm6rnncdz0-configuration.scm" {
		t.Errorf("config = %q", current.ConfigFile)
	}
	if len(current.Channels) != 6 {
		t.Fatalf("channels = %d, want 6", len(current.Channels))
	}
	guix := current.Channels[0]
	if guix.Name != "guix" || guix.Branch != "master" {
		t.Errorf("guix channel = %+v", guix)
	}
	if guix.URL != "https://git.guix.gnu.org/guix.git" {
		t.Errorf("guix url = %q", guix.URL)
	}
	if guix.Commit != "5cea8de04500ba7904e02ee7b53178fb06856e13" {
		t.Errorf("guix commit = %q", guix.Commit)
	}
	if current.Channels[2].Name != "jeans" || current.Channels[2].Commit != "1d5f04e81ab8900de87525c15be80edcb683eac1" {
		t.Errorf("jeans channel = %+v", current.Channels[2])
	}
	for _, generation := range generations[1:] {
		if generation.Current {
			t.Errorf("generation %d marked current", generation.Number)
		}
	}
}

func TestParseHomeGenerations(t *testing.T) {
	generations, err := parseGenerations(Home, readTestdata(t, "home-generations.txt"))
	if err != nil {
		t.Fatal(err)
	}
	if len(generations) != 1 {
		t.Fatalf("generations = %d, want 1", len(generations))
	}
	generation := generations[0]
	if generation.Number != 1975 || !generation.Current {
		t.Errorf("generation = %+v", generation)
	}
	if generation.Label != "" || generation.Kernel != "" {
		t.Errorf("home generation has system fields: %+v", generation)
	}
	if generation.ConfigFile != "/gnu/store/zr07f7nbhlfha1c9zmpb8amxvrx8zbwr-configuration.scm" {
		t.Errorf("config = %q", generation.ConfigFile)
	}
	if len(generation.Channels) != 6 {
		t.Errorf("channels = %d", len(generation.Channels))
	}
}

func TestParseGenerationsTolerant(t *testing.T) {
	data := []byte("some preamble\nGeneration 1\tJan  2 2026 03:04:05\t(current)\n  unknown: value\n  configuration file: /gnu/store/x-configuration.scm\njunk\n")
	generations, err := parseGenerations(System, data)
	if err != nil {
		t.Fatal(err)
	}
	if len(generations) != 1 {
		t.Fatalf("generations = %d", len(generations))
	}
	if generations[0].ConfigFile != "/gnu/store/x-configuration.scm" {
		t.Errorf("config = %q", generations[0].ConfigFile)
	}
	want := time.Date(2026, time.January, 2, 3, 4, 5, 0, time.Local)
	if !generations[0].Time.Equal(want) {
		t.Errorf("time = %v, want %v", generations[0].Time, want)
	}
}
