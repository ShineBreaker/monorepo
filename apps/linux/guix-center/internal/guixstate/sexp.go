// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: MIT

package guixstate

import (
	"fmt"
	"strings"
)

type sexpValue struct {
	atom string
	str  bool
	list []*sexpValue
}

type sexpParser struct {
	data []byte
	pos  int
}

func parseSexp(data []byte) (*sexpValue, error) {
	p := &sexpParser{data: data}
	value, err := p.value()
	if err != nil {
		return nil, err
	}
	p.skipSpace()
	if p.pos < len(p.data) {
		return nil, fmt.Errorf("位置 %d 后有多余内容", p.pos)
	}
	return value, nil
}

func (p *sexpParser) value() (*sexpValue, error) {
	p.skipSpace()
	if p.pos >= len(p.data) {
		return nil, fmt.Errorf("缺少表达式")
	}
	switch p.data[p.pos] {
	case '(':
		return p.list()
	case '"':
		return p.string()
	default:
		start := p.pos
		for p.pos < len(p.data) {
			c := p.data[p.pos]
			if c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '(' || c == ')' {
				break
			}
			p.pos++
		}
		if start == p.pos {
			return nil, fmt.Errorf("位置 %d 的字符无法读取", p.pos)
		}
		return &sexpValue{atom: string(p.data[start:p.pos])}, nil
	}
}

func (p *sexpParser) list() (*sexpValue, error) {
	p.pos++
	value := &sexpValue{}
	for {
		p.skipSpace()
		if p.pos >= len(p.data) {
			return nil, fmt.Errorf("列表未闭合")
		}
		if p.data[p.pos] == ')' {
			p.pos++
			return value, nil
		}
		item, err := p.value()
		if err != nil {
			return nil, err
		}
		value.list = append(value.list, item)
	}
}

func (p *sexpParser) string() (*sexpValue, error) {
	p.pos++
	var b strings.Builder
	for p.pos < len(p.data) {
		c := p.data[p.pos]
		p.pos++
		switch c {
		case '"':
			return &sexpValue{atom: b.String(), str: true}, nil
		case '\\':
			if p.pos >= len(p.data) {
				return nil, fmt.Errorf("字符串未闭合")
			}
			escaped := p.data[p.pos]
			p.pos++
			switch escaped {
			case 'n':
				b.WriteByte('\n')
			case 't':
				b.WriteByte('\t')
			case 'r':
				b.WriteByte('\r')
			case '"', '\\':
				b.WriteByte(escaped)
			default:
				b.WriteByte(escaped)
			}
		default:
			b.WriteByte(c)
		}
	}
	return nil, fmt.Errorf("字符串未闭合")
}

func (p *sexpParser) skipSpace() {
	for p.pos < len(p.data) {
		switch p.data[p.pos] {
		case ' ', '\t', '\n', '\r':
			p.pos++
		case ';':
			for p.pos < len(p.data) && p.data[p.pos] != '\n' {
				p.pos++
			}
		default:
			return
		}
	}
}
