// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package cli

import (
	"bufio"
	"fmt"
	"io"
	"os"
	"syscall"
	"unsafe"
)

// readPassword 是变量以便测试替换；生产值是 readPasswordTTY。
var readPassword = readPasswordTTY

// readPasswordTTY 从 /dev/tty 读一行密码，读的时候关回显。直接开 tty
// 而不是用 stdin：命令行的标准输入常被管道占用，密码提示照旧能问。
func readPasswordTTY(prompt io.Writer) (string, error) {
	tty, err := os.OpenFile("/dev/tty", os.O_RDWR, 0)
	if err != nil {
		return "", fmt.Errorf("打不开 /dev/tty: %w", err)
	}
	defer tty.Close()
	fd := tty.Fd()
	old, err := tcget(fd)
	if err != nil {
		return "", err
	}
	fmt.Fprint(prompt, "密码: ")
	echoOff := *old
	echoOff.Lflag &^= syscall.ECHO
	echoOff.Lflag |= syscall.ICANON | syscall.ISIG
	if err := tcset(fd, &echoOff); err != nil {
		return "", err
	}
	line, readErr := bufio.NewReader(tty).ReadString('\n')
	// 恢复回显优先于读取错误：终端状态是用户的资产。
	restore := tcset(fd, old)
	fmt.Fprintln(prompt)
	if restore != nil {
		return "", restore
	}
	if readErr != nil && len(line) == 0 {
		return "", readErr
	}
	// 去掉行尾换行；用户直接回车是空密码，调用方视为取消。
	for len(line) > 0 && (line[len(line)-1] == '\n' || line[len(line)-1] == '\r') {
		line = line[:len(line)-1]
	}
	return line, nil
}

func tcget(fd uintptr) (*syscall.Termios, error) {
	var term syscall.Termios
	if _, _, errno := syscall.Syscall(syscall.SYS_IOCTL, fd, syscall.TCGETS, uintptr(unsafe.Pointer(&term))); errno != 0 {
		return nil, fmt.Errorf("读终端状态: %w", errno)
	}
	return &term, nil
}

func tcset(fd uintptr, term *syscall.Termios) error {
	if _, _, errno := syscall.Syscall(syscall.SYS_IOCTL, fd, syscall.TCSETS, uintptr(unsafe.Pointer(term))); errno != 0 {
		return fmt.Errorf("写终端状态: %w", errno)
	}
	return nil
}
