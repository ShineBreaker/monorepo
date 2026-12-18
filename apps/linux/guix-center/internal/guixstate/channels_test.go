package guixstate

import (
	"errors"
	"strings"
	"testing"

	"github.com/shinebreaker/guix-center/internal/errs"
)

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

func TestDescribeLockProvenance(t *testing.T) {
	const rev = "0123456789abcdef0123456789abcdef01234567"
	src := `(list (channel (name 'other) (commit "` + rev + `"))
		(channel (name (quote guix)) (url "repo") (branch "main") (commit "` + strings.ToUpper(rev) + `")))`
	got, err := ParseChannelLock([]byte(src))
	if err != nil || len(got) != 2 || ChannelRevision(got, "guix") != rev || got[1].URL != "repo" || got[1].Branch != "main" {
		t.Fatalf("%v: %v", got, err)
	}
	// SHA-256 仓库的频道提交是 64 位。
	long := strings.Repeat("0123456789abcdef", 4)
	if got, err := ParseChannelLock([]byte(`(list (channel (name 'monorepo) (commit "` + strings.ToUpper(long) + `")))`)); err != nil || ChannelRevision(got, "monorepo") != long {
		t.Fatalf("64 位提交: %v: %v", got, err)
	}
	for _, tc := range []struct {
		lock string
		want error
	}{
		{`(list (channel (commit "bad")))`, errs.ErrValidation},
		{`(list (channel (commit "` + strings.Repeat("a", 63) + `")))`, errs.ErrValidation},
		{`(list (channel (commit "a") (commit "b")))`, errs.ErrValidation},
		{`(list (channel (inherit my-channel)))`, errs.ErrUnsupportedShape},
		{`(list (channel (commit my-pinned-revision)))`, errs.ErrUnsupportedShape},
	} {
		if _, err := ParseChannelLock([]byte(tc.lock)); !errors.Is(err, tc.want) {
			t.Errorf("%s: %v", tc.lock, err)
		}
	}
}
