;;; 内核变量：内核参数是 append 里混排的字符串，固件是符号 (list …)；
;;; 两者都是裸数据，不是包集合。
(define %swap-uuid "1234-abcd")

(define %system-firmware
  (list bluez-firmware linux-firmware ovmf-x86-64 sof-firmware))

(define %system-kernel-arguments
  (append (list (string-append "resume=" %swap-uuid))
          (machine-required 'kernel-hardware-arguments)
          (list "kvm.ignore_msrs=1"
                "loglevel=0"
                "nowatchdog"
                "quiet")
          %default-kernel-arguments))
