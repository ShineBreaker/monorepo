// gcfmt formats Scheme on stdin to stdout with the sexp formatter. It is
// the differential-testing front end of internal/sexp.FormatFile.
package main

import (
	"fmt"
	"io"
	"os"

	"github.com/shinebreaker/guix-center/internal/sexp"
)

func main() {
	src, err := io.ReadAll(os.Stdin)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	out, err := sexp.FormatFile(src)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	os.Stdout.Write(out)
}
