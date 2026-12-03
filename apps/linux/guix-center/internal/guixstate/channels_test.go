package guixstate

import "testing"

func TestParseChannelsJSON(t *testing.T) {
	channels, err := parseChannelsJSON(readTestdata(t, "channels.json"))
	if err != nil {
		t.Fatal(err)
	}
	if len(channels) != 6 {
		t.Fatalf("channels = %d, want 6", len(channels))
	}
	guix := channels[0]
	if guix.Name != "guix" || guix.Branch != "master" {
		t.Errorf("guix = %+v", guix)
	}
	if guix.URL != "https://git.guix.gnu.org/guix.git" {
		t.Errorf("url = %q", guix.URL)
	}
	if guix.Commit != "ee51a3fdc1cc768ec71172ecd488167a5f095181" {
		t.Errorf("commit = %q", guix.Commit)
	}
}

func TestParseChannelsText(t *testing.T) {
	channels, err := parseChannelsText(readTestdata(t, "channels.txt"))
	if err != nil {
		t.Fatal(err)
	}
	if len(channels) != 6 {
		t.Fatalf("channels = %d, want 6", len(channels))
	}
	guix := channels[0]
	if guix.Name != "guix" || guix.Branch != "master" {
		t.Errorf("guix = %+v", guix)
	}
	if guix.Commit != "ee51a3fdc1cc768ec71172ecd488167a5f095181" {
		t.Errorf("commit = %q", guix.Commit)
	}
	if channels[5].Name != "rosenthal" || channels[5].Branch != "trunk" {
		t.Errorf("last channel = %+v", channels[5])
	}
}

func TestParseChannelsEmpty(t *testing.T) {
	channels, err := parseChannelsJSON(nil)
	if err != nil {
		t.Fatal(err)
	}
	if len(channels) != 0 {
		t.Errorf("channels = %v", channels)
	}
}
