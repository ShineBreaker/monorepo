// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package buildtree

import (
	"fmt"
	"strings"
)

// ParseDrv reads the outputs and input derivations of one derivation
// file. A Guix .drv is an ATerm term:
//
//	Derive([("out",["/gnu/store/…-foo"],"","")],
//	       [("/gnu/store/…-bash.drv",["out"])],
//	       ["/gnu/store/…-builder"],"x86_64-linux",…)
//
// Only the first two fields are needed to build the dependency tree;
// the rest is parsed only far enough to keep the text honest.
func ParseDrv(data []byte) (outputs []string, inputs []string, err error) {
	p := &atermParser{s: data}
	p.skipSpace()
	head, err := p.parseIdentifier()
	if err != nil {
		return nil, nil, err
	}
	if head != "Derive" {
		return nil, nil, fmt.Errorf("派生物文件不是 Derive 项: %q", head)
	}
	p.skipSpace()
	fields, err := p.parseList('(', ')')
	if err != nil {
		return nil, nil, err
	}
	if len(fields) < 2 {
		return nil, nil, fmt.Errorf("派生物缺少输出或输入字段")
	}
	outList, ok := fields[0].([]any)
	if !ok {
		return nil, nil, fmt.Errorf("派生物的输出字段不是列表")
	}
	for _, raw := range outList {
		tuple, ok := raw.([]any)
		if !ok || len(tuple) < 2 {
			return nil, nil, fmt.Errorf("派生物的输出项形状不对")
		}
		// Guix 的 .drv 里输出路径是字符串：("out","/gnu/store/…","","")。
		// 早先的夹具与旧格式把路径写成单元素列表，两种都收。
		switch path := tuple[1].(type) {
		case string:
			outputs = append(outputs, path)
		case []any:
			for _, rawPath := range path {
				one, ok := rawPath.(string)
				if !ok {
					return nil, nil, fmt.Errorf("派生物的输出路径不是字符串")
				}
				outputs = append(outputs, one)
			}
		default:
			return nil, nil, fmt.Errorf("派生物的输出路径不是字符串或列表")
		}
	}
	inList, ok := fields[1].([]any)
	if !ok {
		return nil, nil, fmt.Errorf("派生物的输入派生字段不是列表")
	}
	for _, raw := range inList {
		tuple, ok := raw.([]any)
		if !ok || len(tuple) == 0 {
			return nil, nil, fmt.Errorf("派生物的输入项形状不对")
		}
		path, ok := tuple[0].(string)
		if !ok {
			return nil, nil, fmt.Errorf("派生物的输入路径不是字符串")
		}
		inputs = append(inputs, path)
	}
	return outputs, inputs, nil
}

// atermParser is a small recursive-descent reader for the subset of
// ATerm that .drv files use: strings, bracketed lists, comma separated
// tuples and bare identifiers. Values are string or []any.
type atermParser struct {
	s []byte
	i int
}

func (p *atermParser) skipSpace() {
	for p.i < len(p.s) {
		switch p.s[p.i] {
		case ' ', '\t', '\n', '\r':
			p.i++
		default:
			return
		}
	}
}

func (p *atermParser) parseIdentifier() (string, error) {
	p.skipSpace()
	start := p.i
	for p.i < len(p.s) {
		c := p.s[p.i]
		if c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '(' || c == ')' || c == '[' || c == ']' || c == ',' || c == '"' {
			break
		}
		p.i++
	}
	if p.i == start {
		return "", fmt.Errorf("派生物在偏移 %d 处缺少标识符", start)
	}
	return string(p.s[start:p.i]), nil
}

func (p *atermParser) parseString() (string, error) {
	if p.i >= len(p.s) || p.s[p.i] != '"' {
		return "", fmt.Errorf("派生物在偏移 %d 处缺少引号", p.i)
	}
	p.i++
	var b strings.Builder
	for p.i < len(p.s) {
		c := p.s[p.i]
		switch c {
		case '"':
			p.i++
			return b.String(), nil
		case '\\':
			p.i++
			if p.i >= len(p.s) {
				return "", fmt.Errorf("派生物的转义不完整")
			}
			switch p.s[p.i] {
			case 'n':
				b.WriteByte('\n')
			case 'r':
				b.WriteByte('\r')
			case 't':
				b.WriteByte('\t')
			case '\\', '"':
				b.WriteByte(p.s[p.i])
			default:
				// 未知转义原样保留字符，路径与参数里极少出现。
				b.WriteByte(p.s[p.i])
			}
			p.i++
		default:
			b.WriteByte(c)
			p.i++
		}
	}
	return "", fmt.Errorf("派生物字符串没有闭合")
}

func (p *atermParser) parseList(open, close byte) ([]any, error) {
	p.skipSpace()
	if p.i >= len(p.s) || p.s[p.i] != open {
		return nil, fmt.Errorf("派生物在偏移 %d 处缺少 %q", p.i, open)
	}
	p.i++
	var out []any
	p.skipSpace()
	if p.i < len(p.s) && p.s[p.i] == close {
		p.i++
		return out, nil
	}
	for {
		v, err := p.parseValue()
		if err != nil {
			return nil, err
		}
		out = append(out, v)
		p.skipSpace()
		if p.i >= len(p.s) {
			return nil, fmt.Errorf("派生物的列表没有闭合")
		}
		switch p.s[p.i] {
		case ',':
			p.i++
			continue
		case close:
			p.i++
			return out, nil
		default:
			return nil, fmt.Errorf("派生物在偏移 %d 处出现意外的 %q", p.i, p.s[p.i])
		}
	}
}

func (p *atermParser) parseValue() (any, error) {
	p.skipSpace()
	if p.i >= len(p.s) {
		return nil, fmt.Errorf("派生物文本提前结束")
	}
	switch p.s[p.i] {
	case '"':
		return p.parseString()
	case '[':
		return p.parseList('[', ']')
	case '(':
		return p.parseList('(', ')')
	default:
		return p.parseIdentifier()
	}
}
