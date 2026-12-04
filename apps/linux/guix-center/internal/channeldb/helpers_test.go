package channeldb

import (
	"os"
	"path/filepath"
	"strings"
)

func mkdir(path string) error { return os.MkdirAll(path, 0o755) }

func writeFile(path, content string) error {
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return err
	}
	return os.WriteFile(path, []byte(content), 0o644)
}

func joinArgs(args []string) string { return strings.Join(args, " ") }
