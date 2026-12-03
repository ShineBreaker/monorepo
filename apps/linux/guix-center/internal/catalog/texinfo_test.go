package catalog

import "testing"

func TestStripTexinfo(t *testing.T) {
	cases := []struct {
		name string
		in   string
		want string
	}{
		{
			name: "inline marks",
			in:   "Run @code{ripgrep} (@command{rg}) on @file{/tmp} with @var{pattern}.",
			want: "Run ripgrep (rg) on /tmp with pattern.",
		},
		{
			name: "uref with text",
			in:   "See @uref{https://example.org, the site}.",
			want: "See the site.",
		},
		{
			name: "uref without text",
			in:   "See @uref{https://example.org}.",
			want: "See https://example.org.",
		},
		{
			name: "url",
			in:   "See @url{https://example.org}.",
			want: "See https://example.org.",
		},
		{
			name: "email",
			in:   "Mail @email{foo@@bar}.",
			want: "Mail foo@bar.",
		},
		{
			name: "at escape",
			in:   "Use @@ in a recipe.",
			want: "Use @ in a recipe.",
		},
		{
			name: "bare at sign in an address",
			in:   "Mail foo@bar.org.",
			want: "Mail foo@bar.org.",
		},
		{
			name: "footnote removed",
			in:   "Text@footnote{This is a note.} continues.",
			want: "Text continues.",
		},
		{
			name: "itemize",
			in:   "Before\n@itemize @bullet\n@item @code{one}\n@item two\n@end itemize\nAfter\n",
			want: "Before\n- one\n- two\nAfter\n",
		},
		{
			name: "enumerate indented",
			in:   "  @enumerate\n  @item first\n  @item second\n  @end enumerate\n",
			want: "  - first\n  - second\n",
		},
		{
			name: "no-arg marks",
			in:   "a@point{}b @bullet{} @minus{} x@dots{}",
			want: "a.b • - x...",
		},
		{
			name: "nested",
			in:   "@code{outer @command{inner}}",
			want: "outer inner",
		},
		{
			name: "acronym",
			in:   "The @acronym{SSH, secure shell} client.",
			want: "The SSH client.",
		},
		{
			name: "abbr",
			in:   "The @abbr{e.g., for example} case.",
			want: "The e.g. case.",
		},
		{
			name: "unknown command keeps its text",
			in:   "@samp{make} and @kbd{C-c}",
			want: "make and C-c",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if got := StripTexinfo(tc.in); got != tc.want {
				t.Errorf("StripTexinfo(%q)\n got %q\nwant %q", tc.in, got, tc.want)
			}
		})
	}
}
