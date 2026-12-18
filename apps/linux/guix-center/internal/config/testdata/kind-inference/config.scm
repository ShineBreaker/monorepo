;;; 三种列表形状：内核参数与固件是裸数据，包集合只有 specifications 锚点。
;;; 形状取自 Guix-configs 的 lib/system/kernel.scm 与 config.scm。
(use-modules (gnu))

(load "lib/kernel.scm")
(load "modules/packages/base.scm")

(define %system
  (operating-system
   (host-name "kind")
   (firmware %system-firmware)
   (kernel-arguments %system-kernel-arguments)
   (packages %system-packages)))

%system
