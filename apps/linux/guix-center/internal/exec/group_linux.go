// SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
//
// SPDX-License-Identifier: LicenseRef-MITNC-1.0

package exec

import (
	"os"
	"runtime"
	"syscall"
	"time"
	"unsafe"
)

// waitid with WNOWAIT leaves the leader waitable, reserving its PID until
// cmd.Wait. Older Linux kernels need that reservation to signal a group.
func waitForGroupLeader(pid int) bool {
	const pPID = 1
	var info [16]uint64 // Linux siginfo_t is 128 bytes
	for {
		_, _, errno := syscall.Syscall6(syscall.SYS_WAITID, pPID, uintptr(pid), uintptr(unsafe.Pointer(&info)), syscall.WEXITED|syscall.WNOWAIT, 0, 0)
		if errno != syscall.EINTR {
			return errno == 0
		}
	}
}

// Linux 6.9+ can signal a process group through the leader's pidfd even
// after the leader is reaped. Take a close-on-exec copy for the timer.
// Without this support, the runner retains the waitable leader instead.
func scheduleGroupTermination(process *os.Process, delay time.Duration) func() {
	var group *os.File
	_ = process.WithHandle(func(fd uintptr) {
		if signalGroupFD(fd, 0) != 0 {
			return
		}
		dup, _, errno := syscall.Syscall(syscall.SYS_FCNTL, fd, syscall.F_DUPFD_CLOEXEC, 3)
		if errno == 0 {
			group = os.NewFile(dup, "job-process-group")
		}
	})
	if group == nil {
		return nil
	}
	fired := make(chan struct{})
	timer := time.AfterFunc(delay, func() {
		signalGroupFD(group.Fd(), syscall.SIGTERM)
		close(fired)
	})
	return func() {
		defer group.Close()
		if signalGroupFD(group.Fd(), 0) == syscall.ESRCH && timer.Stop() {
			return
		}
		<-fired
	}
}

func signalGroupFD(fd uintptr, sig syscall.Signal) syscall.Errno {
	// Linux UAPI pidfd_send_signal. Go's frozen syscall package lacks
	// this trap on most architectures. MIPS ABIs offset the syscall table.
	trap := uintptr(424)
	switch runtime.GOARCH {
	case "mips", "mipsle":
		trap += 4000
	case "mips64", "mips64le":
		trap += 5000
	}
	const pidfdSignalProcessGroup = 1 << 2
	_, _, errno := syscall.Syscall6(trap, fd, uintptr(sig), 0, pidfdSignalProcessGroup, 0, 0)
	return errno
}
