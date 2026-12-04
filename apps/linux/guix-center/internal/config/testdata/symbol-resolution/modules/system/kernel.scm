;;; 内核、内核参数与引导器：入口里都写成符号引用。
(define %system-kernel
  linux-cachyos)

(define %system-kernel-arguments
  (append (list "quiet")
          (list "loglevel=0")
          %default-kernel-arguments))

(define %system-bootloader
  (bootloader-configuration
   (bootloader grub-efi-bootloader)))
