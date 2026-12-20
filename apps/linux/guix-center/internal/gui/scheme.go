// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package gui

import (
	"strings"

	"github.com/egoist/mygo/ui/editor"
)

func schemeLanguage() *editor.Language {
	return &editor.Language{
		Name: "Scheme", Extensions: []string{".scm", ".ss"},
		LineComment: ";", BlockComment: [2]string{"#|", "|#"},
		Brackets:  []editor.BracketPair{{Open: "(", Close: ")"}, {Open: "[", Close: "]"}, {Open: "{", Close: "}"}},
		AutoClose: []editor.BracketPair{{Open: "(", Close: ")"}, {Open: "[", Close: "]"}, {Open: "\"", Close: "\""}},
		WordChars: "-?!*<>=/+.:", TabSize: 2,
		Tokenizer: editor.TokenizerFunc(tokenizeScheme),
	}
}

var schemeKeywords = map[string]bool{}

func init() {
	for _, w := range strings.Fields(`define define* define-public define-module define-syntax define-record-type lambda λ let let* letrec letrec* let-values let*-values if when unless cond case else => and or not begin do while quote quasiquote unquote unquote-splicing use-modules use-package add-to-load-path set! values call/cc call-with-current-continuation dynamic-wind with-exception-handler catch throw error match match-lambda let-keywords define*` + " services packages operating-system home-environment manifest specifications->packages specifications->manifest file-system mapped-device user-account user-group bootloader-configuration shepherd-service simple-service service list append cons cons* car cdr map for-each fold filter remove sort apply string-append lambda* gexp -> local-file program-file plain-file mixed-text-file file-append)") {
		schemeKeywords[w] = true
	}
}

func tokenizeScheme(line string, state uint64, tokens []editor.Token) ([]editor.Token, uint64) {
	toks := tokens[:0]
	emit := func(end int, kind editor.TokenKind) {
		if n := len(toks); n > 0 && toks[n-1].Kind == kind && kind == editor.TokenText && toks[n-1].End == end {
			return
		}
		toks = append(toks, editor.Token{End: end, Kind: kind})
	}
	i := 0
	if state == 1 { // 续接字符串
		j := 0
		for j < len(line) {
			if line[j] == '\\' {
				j += 2
				continue
			}
			if line[j] == '"' {
				j++
				break
			}
			j++
		}
		if j > len(line) {
			j = len(line)
		}
		emit(j, editor.TokenString)
		i = j
		if !(j > 0 && line[j-1] == '"') {
			return toks, 1
		}
		state = 0
	} else if state == 2 { // 续接块注释
		j := strings.Index(line, "|#")
		if j < 0 {
			emit(len(line), editor.TokenComment)
			return toks, 2
		}
		emit(j+2, editor.TokenComment)
		i = j + 2
		state = 0
	}
	for i < len(line) {
		rest := line[i:]
		c := line[i]
		switch {
		case c == ';':
			emit(len(line), editor.TokenComment)
			i = len(line)
		case strings.HasPrefix(rest, "#|"):
			j := strings.Index(rest[2:], "|#")
			if j < 0 {
				emit(len(line), editor.TokenComment)
				return toks, 2
			}
			emit(i+2+j+2, editor.TokenComment)
			i += 2 + j + 2
		case c == '"':
			j := i + 1
			for j < len(line) {
				if line[j] == '\\' {
					j += 2
					continue
				}
				if line[j] == '"' {
					j++
					break
				}
				j++
			}
			if j > len(line) {
				j = len(line)
			}
			emit(j, editor.TokenString)
			i = j
			if !(j > i-1 && j > 0 && line[j-1] == '"') {
				return toks, 1
			}
		case c == ' ' || c == '\t':
			j := i
			for j < len(line) && (line[j] == ' ' || line[j] == '\t') {
				j++
			}
			emit(j, editor.TokenText)
			i = j
		case c == '(' || c == ')' || c == '[' || c == ']' || c == '{' || c == '}' || c == '\'' || c == '`':
			emit(i+1, editor.TokenPunctuation)
			i++
		case strings.HasPrefix(rest, "#t") || strings.HasPrefix(rest, "#f") || strings.HasPrefix(rest, "#true") || strings.HasPrefix(rest, "#false"):
			j := i + 2
			for j < len(line) && !isSpace(line[j]) && line[j] != '(' && line[j] != ')' {
				j++
			}
			emit(j, editor.TokenConstant)
			i = j
		case strings.HasPrefix(rest, "#\\"):
			j := i + 2
			for j < len(line) && !isSpace(line[j]) && line[j] != '(' && line[j] != ')' {
				j++
			}
			emit(j, editor.TokenConstant)
			i = j
		case strings.HasPrefix(rest, "#:") || strings.HasPrefix(rest, "#~") || strings.HasPrefix(rest, "#$"):
			j := i
			for j < len(line) && !isSpace(line[j]) && line[j] != '(' && line[j] != ')' {
				j++
			}
			emit(j, editor.TokenProperty)
			i = j
		case c >= '0' && c <= '9' || (c == '-' || c == '+' || c == '.') && i+1 < len(line) && line[i+1] >= '0' && line[i+1] <= '9' || c == '#' && i+1 < len(line) && strings.ContainsRune("xbodei", rune(line[i+1])):
			j := i + 1
			for j < len(line) && !isSpace(line[j]) && line[j] != '(' && line[j] != ')' {
				j++
			}
			emit(j, editor.TokenNumber)
			i = j
		case c == '%' || c == '$':
			j := i + 1
			for j < len(line) && isWordByte(line[j]) {
				j++
			}
			emit(j, editor.TokenVariable)
			i = j
		case isAlpha(c):
			j := i + 1
			for j < len(line) && isWordByte(line[j]) {
				j++
			}
			word := line[i:j]
			kind := editor.TokenText
			if schemeKeywords[word] {
				kind = editor.TokenKeyword
			} else if strings.HasSuffix(word, "?") || strings.HasPrefix(word, "make-") || strings.HasPrefix(word, "%") {
				kind = editor.TokenFunction
			} else if k := j; k < len(line) && line[k] == '(' {
				kind = editor.TokenFunction
			}
			emit(j, kind)
			i = j
		default:
			j := i + 1
			for j < len(line) && !isSpace(line[j]) && strings.IndexByte("()[]{}\"';", line[j]) < 0 {
				j++
			}
			emit(j, editor.TokenText)
			i = j
		}
	}
	return toks, state
}

func indexOf(xs []string, x string) int {
	for i, v := range xs {
		if v == x {
			return i
		}
	}
	return 0
}

func isSpace(b byte) bool { return b == ' ' || b == '\t' }
func isAlpha(b byte) bool { return b >= 'a' && b <= 'z' || b >= 'A' && b <= 'Z' }
func isWordByte(b byte) bool {
	return isAlpha(b) || b >= '0' && b <= '9' || strings.IndexByte("-?!*<>=/+.:", b) >= 0
}
