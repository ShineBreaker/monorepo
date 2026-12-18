;;; 红米档案：符号键与五类值。
(define %machine
  '((id . "redmi")
    (host-name . "BrokenShine-Laptop")
    (cpu-vendor . intel)
    (cpu-cores . 22)
    (guix-max-jobs . 6)
    (thermald-adaptive? . #t)
    (ac-supply-name . #f)
    (kernel-hardware-arguments . ("kvm_intel.nested=1" "module_blacklist=xe"))
    (ppd-ac . (("power-saver" . "redmibook-battery") ("balanced" . "redmibook-ac")))
    (guix-http-proxy . "http://127.0.0.1:7890")
    (kernel . linux-cachyos)
    (ssh-password? . #f)))
