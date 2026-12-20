// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

// Package cmdline is the shared command line argument parser of the
// repository: options may appear before, between or after positional
// arguments, values arrive as --name=value, --name value or -x value,
// and everything after -- is positional. gcmigrate and the guix-center
// command line both build their subcommand tables on it, so the two
// parse identically and neither drifts.
package cmdline

import (
	"errors"
	"fmt"
	"strings"
)

// UsageError marks a command line the tool refuses to interpret: exit 2,
// as opposed to a real failure at exit 1.
type UsageError struct{ msg string }

func (e *UsageError) Error() string { return e.msg }

// Usagef formats one UsageError.
func Usagef(format string, args ...any) error {
	return &UsageError{msg: fmt.Sprintf(format, args...)}
}

// IsUsage reports whether err wraps a UsageError.
func IsUsage(err error) bool {
	var usage *UsageError
	return errors.As(err, &usage)
}

// FlagKind says whether an option takes a value; the parser and the help
// output read the same declaration.
type FlagKind uint8

const (
	Bool   FlagKind = iota // 无值开关
	Value                  // 单值
	Repeat                 // 可重复的多值
)

// Spec declares one option. Alias is the short name without its dash,
// Value the value placeholder for help output.
type Spec struct {
	Name  string
	Alias string
	Kind  FlagKind
	Value string
	Help  string
}

// Parsed is the result of parsing one subcommand's arguments.
type Parsed struct {
	FlagSet    map[string]bool
	ValueSet   map[string]string
	ListSet    map[string][]string
	Positional []string
	Help       bool
}

// Given reports whether the option appeared on the command line, whether
// it takes a value or not.
func (p Parsed) Given(name string) bool {
	if p.FlagSet[name] {
		return true
	}
	if _, ok := p.ValueSet[name]; ok {
		return true
	}
	_, ok := p.ListSet[name]
	return ok
}

// Str is the value of a single-value option, empty when absent.
func (p Parsed) Str(name string) string { return p.ValueSet[name] }

// List is the repeated values of a repeatable option in order.
func (p Parsed) List(name string) []string { return p.ListSet[name] }

// ParseArgs reads a subcommand's command line.
func ParseArgs(specs []Spec, args []string) (Parsed, error) {
	p := Parsed{FlagSet: map[string]bool{}, ValueSet: map[string]string{}, ListSet: map[string][]string{}}
	byName := make(map[string]Spec, 2*len(specs))
	for _, spec := range specs {
		byName["--"+spec.Name] = spec
		if spec.Alias != "" {
			byName["-"+spec.Alias] = spec
		}
	}
	for i := 0; i < len(args); i++ {
		arg := args[i]
		switch {
		case arg == "--":
			p.Positional = append(p.Positional, args[i+1:]...)
			return p, nil
		case arg == "-h" || arg == "--help":
			p.Help = true
		case strings.HasPrefix(arg, "-") && arg != "-":
			key, text, inline := strings.Cut(arg, "=")
			spec, ok := byName[key]
			if !ok {
				return p, Usagef("未知选项 %s（--help 看用法）", key)
			}
			if spec.Kind == Bool {
				if inline {
					return p, Usagef("选项 %s 不接值", key)
				}
				p.FlagSet[spec.Name] = true
				continue
			}
			if !inline {
				if i+1 >= len(args) {
					return p, Usagef("选项 %s 缺少值", key)
				}
				i++
				text = args[i]
			}
			if spec.Kind == Repeat {
				p.ListSet[spec.Name] = append(p.ListSet[spec.Name], text)
			} else {
				p.ValueSet[spec.Name] = text
			}
		default:
			p.Positional = append(p.Positional, arg)
		}
	}
	return p, nil
}

// FormatFlags renders the 选项: block of one subcommand's help, shared
// by both command line front ends so the columns align the same way.
func FormatFlags(specs []Spec) []string {
	var lines []string
	for _, spec := range specs {
		name := "--" + spec.Name
		if spec.Alias != "" {
			name = "-" + spec.Alias + ", --" + spec.Name
		}
		if spec.Kind != Bool {
			name += " <" + spec.Value + ">"
		}
		lines = append(lines, fmt.Sprintf("  %-32s %s", name, spec.Help))
	}
	return lines
}
